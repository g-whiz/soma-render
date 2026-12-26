use std::collections::HashMap;
use std::fs;
use std::time::{Duration, Instant};

use soma_render::scene::{Image, Input, LightShape, MaterialSlots, Mesh, Scene, Value, VertexData};
use soma_render_usd::{ErrorKind, ReadOptions, read_scene};

use crate::common::{Files, data, lenient};

const SEED: u64 = 0x5eed_0f50_0a5e_4e4d;
const FILES_PER_SCENE: usize = 60;
const TIME_LIMIT: Duration = Duration::from_secs(60);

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

fn small_limits(max_scene_bytes: u64) -> ReadOptions {
    let mut options = lenient();
    options.asset_roots.push(data("scenes/assets"));
    options.limits.max_scene_bytes = max_scene_bytes;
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

fn texts_and_images(scene: &Scene) -> (usize, HashMap<*const u8, usize>) {
    let mut texts = 0;
    let mut images = HashMap::new();
    let mut add_image = |image: &Image| {
        images.insert(image.bytes.as_ptr(), image.bytes.len());
        image.name.len()
    };
    for (_, light) in scene.lights() {
        if let LightShape::Dome {
            image: Some(image), ..
        } = &light.shape
        {
            texts += add_image(image);
        }
    }
    for (_, material) in scene.materials() {
        texts += material.name.len() + material.graph.surface().output.len();
        for node in material.graph.nodes() {
            texts += node.name.len() + node.definition.len();
            for (name, input) in &node.inputs {
                texts += name.len();
                texts += match input {
                    Input::Connection(source) => source.output.len(),
                    Input::Value(Value::Text(text)) => text.len(),
                    Input::Value(Value::Image(image)) => add_image(image),
                    Input::Value(_) => 0,
                };
            }
        }
    }
    (texts, images)
}

fn scene_bytes(scene: &Scene) -> u64 {
    let meshes: HashMap<_, _> = scene
        .objects()
        .map(|(_, object)| (object.mesh.points().as_ptr(), mesh_bytes(&object.mesh)))
        .collect();
    let (texts, images) = texts_and_images(scene);
    let bytes = meshes.values().chain(images.values()).sum::<usize>() + texts;
    u64::try_from(bytes).unwrap()
}

fn check_mutations(extension: &str, min_scenes: usize, min_over_limit: usize) {
    let mut random = Random(SEED);
    let files = Files::new();
    fs::create_dir(files.path("assets")).unwrap();
    for asset in ["prop.usda", "post.usda", "base.usda", "checker.png"] {
        let source = data(&format!("scenes/assets/{asset}"));
        fs::copy(source, files.path(&format!("assets/{asset}"))).unwrap();
    }
    let path = files.path(&format!("mutated.{extension}"));
    let mut scene_count = 0;
    let mut over_limit_count = 0;
    for scene in SCENES {
        let original = fs::read(data(&format!("scenes/{scene}.{extension}"))).unwrap();
        fs::write(&path, &original).unwrap();
        let whole = read_scene(&path, &small_limits(u64::MAX)).unwrap().scene;
        let whole_bytes = scene_bytes(&whole);
        for number in 0..FILES_PER_SCENE {
            let max_scene_bytes = whole_bytes >> (number % 2);
            let options = small_limits(max_scene_bytes);
            fs::write(&path, mutate(&mut random, &original)).unwrap();
            println!("mutation {number} of {scene}.{extension}");
            let start = Instant::now();
            let result = read_scene(&path, &options);
            assert!(start.elapsed() < TIME_LIMIT);
            match result {
                Ok(outcome) => {
                    scene_count += 1;
                    assert!(outcome.scene.instances().len() <= 1000);
                    assert!(scene_bytes(&outcome.scene) <= max_scene_bytes);
                    assert!(outcome.diagnostics.len() <= 20);
                }
                Err(error) => match error.kind() {
                    ErrorKind::Syntax | ErrorKind::UnsupportedFormat => {}
                    ErrorKind::LimitExceeded => {
                        let is_memory = error.to_string().contains("max_scene_bytes");
                        over_limit_count += usize::from(is_memory);
                    }
                    _ => panic!("{error}"),
                },
            }
        }
    }
    println!("{scene_count} mutated files gave a scene, {over_limit_count} were too large");
    assert!(scene_count >= min_scenes);
    assert!(over_limit_count >= min_over_limit);
}

#[test]
fn mutated_text_files_give_a_result() {
    check_mutations("usda", 8, 10);
}

#[test]
fn mutated_binary_files_give_a_result() {
    check_mutations("usdc", 17, 11);
}

#[test]
fn mutated_packages_give_a_result() {
    check_mutations("usdz", 6, 2);
}
