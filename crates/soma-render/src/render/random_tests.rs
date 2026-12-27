use super::SampleId;
use super::light::MAX_LIGHTS;
use super::random_port::{
    RandomSet, SOBOL_DIRECTIONS, choose_index, mixed_seeds, random_bits, unit_number,
};
use super::sampling_tests::check_counts;

type Relation<'a, T> = (&'a str, &'a dyn Fn(u32) -> [[T; 4]; 2]);

const ONE_IN_A_BILLION: f64 = 6.109;

const SETS: [(RandomSet, u32); 6] = [
    (RandomSet::Camera, 0),
    (RandomSet::Direction, 0),
    (RandomSet::Light, 0),
    (RandomSet::Roulette, 0),
    (RandomSet::Direction, 1),
    (RandomSet::Light, 7),
];

fn interval(bits: u32, count_of_bits: u32) -> usize {
    usize::try_from(u64::from(bits) >> (32 - count_of_bits)).unwrap()
}

fn choices() -> impl Iterator<Item = [u32; 2]> {
    let largest = u32::try_from(MAX_LIGHTS).unwrap();
    (1..=largest).flat_map(|count| {
        let edges = [
            0,
            1,
            0xffff,
            0x1_0000,
            0x1_ffff,
            0x8000_0000,
            0xffff_0000,
            u32::MAX,
        ];
        edges.map(|random| [count, random])
    })
}

#[test]
fn choice_of_an_index_is_the_product_in_64_bits() {
    for [count, random] in choices() {
        let product = u64::from(random) * u64::from(count);
        let [index, rest] = choose_index(count, random).map(u64::from);
        assert_eq!((index << 32) | rest, product, "{random} of {count}");
        assert!(index < u64::from(count), "{random} of {count}");
    }
}

#[test]
fn direction_numbers_follow_the_primitive_polynomials() {
    let first = |place: usize| 1_u32 << (31 - place);
    let mut expected: Vec<_> = (0..32).map(|place| [first(place), 0, 0, 0]).collect();
    let polynomials: [(&[u32], &[usize]); 3] = [(&[1], &[]), (&[1, 3], &[1]), (&[1, 3, 1], &[2])];
    for (axis, (initial, taps)) in (1..).zip(polynomials) {
        let degree = initial.len();
        for place in 0..32 {
            expected[place][axis] = if place < degree {
                initial[place] * first(place)
            } else {
                let oldest = expected[place - degree][axis];
                taps.iter()
                    .fold(oldest ^ (oldest >> degree), |number, &distance| {
                        number ^ expected[place - distance][axis]
                    })
            };
        }
    }
    for (place, numbers) in expected.into_iter().enumerate() {
        assert_eq!(
            SOBOL_DIRECTIONS[place],
            numbers.map(u32::reverse_bits),
            "bit {place}"
        );
    }
}

#[test]
fn sets_of_a_path_have_different_numbers() {
    const DEPTHS: u32 = 1000;

    let mut numbers = vec![RandomSet::Camera.number(0)];
    for depth in 0..DEPTHS {
        for set in [RandomSet::Direction, RandomSet::Light, RandomSet::Roulette] {
            numbers.push(set.number(depth));
        }
    }
    let count = numbers.len();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), count);
}

#[test]
fn seeds_of_neighbours_do_not_correlate_in_their_lowest_bits() {
    const COUNT: u32 = 1 << 14;

    for [pixel, set, seed] in [[4321, 3, 7], [99, 4, 3], [1, 0, 0]] {
        let relations: [Relation<'_, u32>; 6] = [
            ("the next pixel", &|it| {
                [[it, set, seed, 0], [it + 1, set, seed, 0]]
            }),
            ("the next set", &|it| {
                [[it, set, seed, 0], [it, set + 1, seed, 0]]
            }),
            ("the next seed", &|it| {
                [[it, set, seed, 0], [it, set, seed + 1, 0]]
            }),
            ("the next seed of one pixel", &|it| {
                [[pixel, set, it, 0], [pixel, set, it + 1, 0]]
            }),
            ("the next pixel over the seeds", &|it| {
                [[pixel, set, it, 0], [pixel + 1, set, it, 0]]
            }),
            ("the seed of the order", &|it| {
                [[it, set, seed, 0], [it, set, seed, 1]]
            }),
        ];
        for (name, pair) in relations {
            let mut equal = [[0_u32; 4]; 4];
            for it in 0..COUNT {
                let [first, second] = pair(it).map(mixed_seeds);
                for (row, first) in equal.iter_mut().zip(first) {
                    for (count, second) in row.iter_mut().zip(second) {
                        *count += u32::from((first ^ second) & 1 == 0);
                    }
                }
            }
            for count in equal.into_iter().flatten() {
                let score =
                    (2.0 * f64::from(count) / f64::from(COUNT) - 1.0) * f64::from(COUNT).sqrt();
                assert!(
                    score.abs() < ONE_IN_A_BILLION,
                    "{name}, with {pixel}, {set}, {seed}: {score} standard errors"
                );
            }
        }
    }
}

#[test]
fn points_of_a_pixel_fill_every_elementary_interval_once() {
    const MOST_BITS: u32 = 10;

    for (set, depth) in SETS {
        for (pixel, seed, sequence) in [
            (0, 0, 0),
            (1, 0, 3),
            (12_345, 7, 1),
            (u32::MAX, u32::MAX, 0),
        ] {
            for bits in 0..=MOST_BITS {
                for block in [0, 1, 6] {
                    let first = block << bits;
                    let points: Vec<_> = (first..first + (1 << bits))
                        .map(|index| {
                            let sample = SampleId {
                                index,
                                seed,
                                sequence,
                            };
                            random_bits(pixel, sample, set, depth)
                        })
                        .collect();
                    let fills = |name: &str, interval_of: &dyn Fn(&[u32; 4]) -> usize| {
                        let mut is_filled = vec![false; 1 << bits];
                        for point in &points {
                            let interval = &mut is_filled[interval_of(point)];
                            assert!(
                                !*interval,
                                "{set:?} at depth {depth}, pixel {pixel}, seed {seed}: \
                                 two of 2^{bits} points from {first} share an interval of {name}"
                            );
                            *interval = true;
                        }
                    };
                    for axis in 0..4 {
                        fills(&format!("axis {axis}"), &|point| {
                            interval(point[axis], bits)
                        });
                    }
                    for across in 0..=bits {
                        fills(&format!("2^{across} columns"), &|&[x, y, ..]| {
                            (interval(x, across) << (bits - across)) | interval(y, bits - across)
                        });
                    }
                }
            }
        }
    }
}

#[test]
fn each_point_is_uniform_over_the_seeds() {
    const SEEDS: u32 = 1 << 16;
    const PAIRS: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];

    for index in [0, 1, 2, 3, 5, 100, 65_535, 16_777_215] {
        let mut single = vec![vec![0_u32; 256]; 4];
        let mut pairs = vec![vec![0_u32; 256]; PAIRS.len()];
        for seed in 0..SEEDS {
            let sample = SampleId {
                index,
                seed,
                sequence: 2,
            };
            let point = random_bits(4321, sample, RandomSet::Light, 1);
            for (counts, bits) in single.iter_mut().zip(point) {
                counts[interval(bits, 8)] += 1;
            }
            for (counts, [first, second]) in pairs.iter_mut().zip(PAIRS) {
                counts[(interval(point[first], 4) << 4) | interval(point[second], 4)] += 1;
            }
        }
        let even = [1.0 / 256.0; 256];
        for (axis, counts) in single.iter().enumerate() {
            check_counts(&format!("index {index}, axis {axis}"), counts, &even);
        }
        for (counts, axes) in pairs.iter().zip(PAIRS) {
            check_counts(&format!("index {index}, axes {axes:?}"), counts, &even);
        }
    }
}

#[test]
fn numbers_of_other_sets_pixels_seeds_and_sequences_do_not_correlate() {
    const COUNT: u32 = 1 << 14;

    let in_sequence = |sequence, pixel, index, seed, set, depth| {
        let sample = SampleId {
            index,
            seed,
            sequence,
        };
        random_bits(pixel, sample, set, depth).map(|bits| unit_number(bits) - 0.5)
    };
    let numbers = |pixel, index, seed, set, depth| in_sequence(0, pixel, index, seed, set, depth);
    let mut largest = 0.0_f64;
    for index in [0, 7, 1000] {
        let set = RandomSet::Direction;
        let here = |it| numbers(it, index, 3, set, 1);
        let over_seeds = |it| numbers(99, index, it, set, 1);
        let roulette = |it| numbers(it, index, 3, RandomSet::Roulette, 1);
        let relations: &[Relation<'_, f64>] = &[
            ("the next sequence", &|it| {
                [here(it), in_sequence(1, it, index, 3, set, 1)]
            }),
            ("the next pixel", &|it| [here(it), here(it + 1)]),
            ("the pixel below", &|it| [here(it), here(it + 1920)]),
            ("the next seed", &|it| {
                [here(it), numbers(it, index, 4, set, 1)]
            }),
            ("the next seed of one pixel", &|it| {
                [over_seeds(it), over_seeds(it + 1)]
            }),
            ("the light set", &|it| {
                [here(it), numbers(it, index, 3, RandomSet::Light, 1)]
            }),
            ("the camera set", &|it| {
                [here(it), numbers(it, index, 3, RandomSet::Camera, 0)]
            }),
            ("the next depth", &|it| {
                [here(it), numbers(it, index, 3, set, 2)]
            }),
            ("the roulette set", &|it| [here(it), roulette(it)]),
            ("the light set and the roulette set", &|it| {
                [numbers(it, index, 3, RandomSet::Light, 1), roulette(it)]
            }),
            ("the roulette set and the next depth", &|it| {
                [roulette(it), numbers(it, index, 3, set, 2)]
            }),
        ];
        for &(name, pair) in relations {
            let mut products = [[0.0; 4]; 4];
            for it in 0..COUNT {
                let [first, second] = pair(it);
                for (row, first) in products.iter_mut().zip(first) {
                    for (sum, second) in row.iter_mut().zip(second) {
                        *sum += 12.0 * first * second;
                    }
                }
            }
            for product in products.into_iter().flatten() {
                let score = product / f64::from(COUNT).sqrt();
                largest = largest.max(score.abs());
                assert!(
                    score.abs() < ONE_IN_A_BILLION,
                    "index {index}, {name}: {score} standard errors"
                );
            }
        }
    }
    println!("the largest correlation is {largest:.2} standard errors from zero");
}

mod gpu {
    use slango::Buffer;

    use super::{RandomSet, SampleId, choices, choose_index, random_bits};
    use crate::gpu::kernel::KernelSource;
    use crate::render::testing::context;

    const NUMBERS: KernelSource = KernelSource {
        file: "random.slang",
        body: r#"
struct ProbeInputs
{
    StructuredBuffer<uint4> samples;
}

struct ProbeOutputs
{
    RWStructuredBuffer<uint4> numbers;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void write(uint3 thread : SV_DispatchThreadID)
{
    uint4 it = inputs.samples[thread.x];
    SampleId sample = { it.y, it.z, it.w >> 16 };
    outputs.numbers[thread.x] =
        randomBits(it.x, sample, RandomSet(it.w & 3), (it.w >> 2) & 0xff);
}
"#,
        color: None,
    };

    #[test]
    fn gpu_numbers_are_those_of_the_port() {
        const COUNT: u32 = 1 << 16;

        let context = context();
        let sets = [
            RandomSet::Camera,
            RandomSet::Direction,
            RandomSet::Light,
            RandomSet::Roulette,
        ];
        let samples: Vec<_> = (0..COUNT)
            .map(|it| {
                let index = if it % 2 == 0 { it } else { it.reverse_bits() };
                let set = it % 512 + ((it % 5) << 16);
                [it.wrapping_mul(7919), index, it.wrapping_mul(97), set]
            })
            .collect();
        let module = context.load_kernel(&NUMBERS, None).unwrap();
        let inputs = Buffer::from_slice(context.device(), &samples).unwrap();
        let numbers = Buffer::<[u32; 4]>::zeroed(context.device(), samples.len()).unwrap();
        let mut call = module.kernel("write").unwrap().call();
        call.bind("inputs.samples", &inputs)
            .bind("outputs.numbers", &numbers)
            .dispatch([COUNT, 1, 1])
            .unwrap();
        for (sample, found) in samples.iter().zip(numbers.read().unwrap()) {
            let &[pixel, index, seed, set] = sample;
            let kind = sets[usize::try_from(set % 4).unwrap()];
            let sample_id = SampleId {
                index,
                seed,
                sequence: set >> 16,
            };
            let expected = random_bits(pixel, sample_id, kind, (set >> 2) & 0xff);
            assert_eq!(found, expected, "{sample:?}");
        }
    }

    const CHOICES: KernelSource = KernelSource {
        file: "random.slang",
        body: r#"
struct ProbeInputs
{
    StructuredBuffer<uint4> choices;
}

struct ProbeOutputs
{
    RWStructuredBuffer<uint4> chosen;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void choose(uint3 thread : SV_DispatchThreadID)
{
    uint2 choice = inputs.choices[thread.x].xy;
    uint index = chooseIndex(choice.x, choice.y);
    outputs.chosen[thread.x] = uint4(index, choice.y, 0, 0);
}
"#,
        color: None,
    };

    #[test]
    fn gpu_choices_of_an_index_are_those_of_the_port() {
        let context = context();
        let choices: Vec<_> = choices()
            .map(|[count, random]| [count, random, 0, 0])
            .collect();
        let module = context.load_kernel(&CHOICES, None).unwrap();
        let inputs = Buffer::from_slice(context.device(), &choices).unwrap();
        let chosen = Buffer::<[u32; 4]>::zeroed(context.device(), choices.len()).unwrap();
        let mut call = module.kernel("choose").unwrap().call();
        call.bind("inputs.choices", &inputs)
            .bind("outputs.chosen", &chosen)
            .dispatch([u32::try_from(choices.len()).unwrap(), 1, 1])
            .unwrap();
        for ([count, random, ..], [index, rest, ..]) in
            choices.into_iter().zip(chosen.read().unwrap())
        {
            let expected = choose_index(count, random);
            assert_eq!([index, rest], expected, "{random} of {count}");
        }
    }
}
