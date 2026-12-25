use std::fs;
use std::sync::Arc;

use soma_render::scene::{MaterialSlots, Mesh, Scene, VertexData};
use soma_render_usd::{ErrorKind, ReadOptions, read_scene};

use crate::common::{Files, data, lenient};

const SEED: u64 = 0x5eed_0f50_0a5e_4e4d;
const FILES_PER_SCENE: usize = 60;
const MAX_SCENE_BYTES: u64 = 1 << 20;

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
    options.limits.max_scene_bytes = MAX_SCENE_BYTES;
    options.limits.max_prims = 1000;
    options.limits.max_instances = 1000;
    options.limits.max_diagnostics = 20;
    options
}

fn vertex_bytes<T>(data: Option<&VertexData<T>>) -> usize {
    data.map_or(0, |data| match data {
        VertexData::PerPoint(values) | VertexData::PerCorner(values) => size_of_val(&**values),
    })
}

fn mesh_bytes(mesh: &Mesh) -> usize {
    let slots = match mesh.material_slots() {
        MaterialSlots::Single => 0,
        MaterialSlots::PerTriangle { count: _, slots } => size_of_val(&**slots),
    };
    size_of_val(&**mesh.points())
        + size_of_val(&**mesh.triangles())
        + size_of_val(&**mesh.source_faces())
        + vertex_bytes(mesh.normals())
        + vertex_bytes(mesh.uvs())
        + slots
}

fn scene_bytes(scene: &Scene) -> u64 {
    let mut meshes: Vec<&Mesh> = Vec::new();
    for (_, object) in scene.objects() {
        if !meshes
            .iter()
            .any(|mesh| Arc::ptr_eq(mesh.points(), object.mesh.points()))
        {
            meshes.push(&object.mesh);
        }
    }
    let bytes: usize = meshes.into_iter().map(mesh_bytes).sum();
    u64::try_from(bytes).unwrap()
}

fn check_mutations(extension: &str, min_scenes: usize) {
    let mut random = Random(SEED);
    let files = Files::new();
    fs::create_dir(files.path("assets")).unwrap();
    for asset in ["prop.usda", "post.usda", "base.usda", "checker.png"] {
        let source = data(&format!("scenes/assets/{asset}"));
        fs::copy(source, files.path(&format!("assets/{asset}"))).unwrap();
    }
    let path = files.path(&format!("mutated.{extension}"));
    let options = small_limits();
    let mut scene_count = 0;
    for scene in SCENES {
        let original = fs::read(data(&format!("scenes/{scene}.{extension}"))).unwrap();
        for number in 0..FILES_PER_SCENE {
            fs::write(&path, mutate(&mut random, &original)).unwrap();
            println!("mutation {number} of {scene}.{extension}");
            match read_scene(&path, &options) {
                Ok(outcome) => {
                    scene_count += 1;
                    assert!(outcome.scene.instances().len() <= 1000);
                    assert!(scene_bytes(&outcome.scene) <= MAX_SCENE_BYTES);
                    assert!(outcome.diagnostics.len() <= 20);
                }
                Err(error) => assert!(
                    matches!(
                        error.kind(),
                        ErrorKind::Syntax | ErrorKind::UnsupportedFormat | ErrorKind::LimitExceeded
                    ),
                    "{error}"
                ),
            }
        }
    }
    println!("{scene_count} mutated files gave a scene");
    assert!(scene_count >= min_scenes);
}

#[test]
fn mutated_text_files_give_a_result() {
    check_mutations("usda", 15);
}

#[test]
fn mutated_binary_files_give_a_result() {
    check_mutations("usdc", 20);
}

#[test]
fn mutated_packages_give_a_result() {
    check_mutations("usdz", 5);
}
