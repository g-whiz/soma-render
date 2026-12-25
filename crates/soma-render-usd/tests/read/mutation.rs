use std::fs;
use std::time::{Duration, Instant};

use soma_render_usd::{ReadOptions, read_scene};

use crate::common::{Files, data, lenient};

const SEED: u64 = 0x5eed_0f50_0a5e_4e4d;
const FILES_PER_SCENE: usize = 60;
const TIME_LIMIT: Duration = Duration::from_secs(20);

const SCENES: [&str; 5] = [
    "geometry",
    "composition",
    "instances",
    "lights",
    "materials",
];

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        let limit = u64::try_from(limit.max(1)).unwrap();
        usize::try_from(self.next() % limit).unwrap()
    }

    fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }
}

fn mutate(random: &mut Random, original: &[u8]) -> Vec<u8> {
    let mut bytes = original.to_vec();
    for _ in 0..=random.below(4) {
        let at = random.below(bytes.len());
        let length = random.below(40).min(bytes.len() - at);
        match random.below(6) {
            0 => bytes[at] ^= 1 << random.below(8),
            1 => bytes[at] = random.byte(),
            2 => bytes.truncate(at.max(1)),
            3 => {
                bytes.drain(at..at + length);
                bytes.push(b'\n');
            }
            4 => {
                let copy = bytes[at..at + length].to_vec();
                let to = random.below(bytes.len());
                bytes.splice(to..to, copy);
            }
            _ => {
                let number = [0, u64::MAX, 1 << 31, 1 << 40][random.below(4)].to_le_bytes();
                let end = (at + number.len()).min(bytes.len());
                let count = end - at;
                bytes[at..end].copy_from_slice(&number[..count]);
            }
        }
    }
    bytes
}

fn small_limits() -> ReadOptions {
    let mut options = lenient();
    options.asset_roots.push(data("scenes/assets"));
    options.limits.max_scene_bytes = 1 << 20;
    options.limits.max_prims = 1000;
    options.limits.max_instances = 1000;
    options.limits.max_diagnostics = 20;
    options
}

fn check_mutations(extension: &str) {
    let mut random = Random(SEED);
    let files = Files::new();
    fs::create_dir(files.path("assets")).unwrap();
    for asset in ["prop.usda", "post.usda", "base.usda", "checker.png"] {
        let source = data(&format!("scenes/assets/{asset}"));
        fs::copy(source, files.path(&format!("assets/{asset}"))).unwrap();
    }
    let path = files.path(&format!("mutated.{extension}"));
    let options = small_limits();
    for scene in SCENES {
        let original = fs::read(data(&format!("scenes/{scene}.{extension}"))).unwrap();
        for number in 0..FILES_PER_SCENE {
            fs::write(&path, mutate(&mut random, &original)).unwrap();
            println!("mutation {number} of {scene}.{extension}");
            let start = Instant::now();
            match read_scene(&path, &options) {
                Ok(outcome) => {
                    assert!(outcome.scene.instances().len() <= 1000);
                    assert!(outcome.diagnostics.len() <= 20);
                }
                Err(error) => assert_ne!(error.to_string(), ""),
            }
            assert!(start.elapsed() < TIME_LIMIT);
        }
    }
}

#[test]
fn mutated_text_files_give_a_result() {
    check_mutations("usda");
}

#[test]
fn mutated_binary_files_give_a_result() {
    check_mutations("usdc");
}

#[test]
fn mutated_packages_give_a_result() {
    check_mutations("usdz");
}
