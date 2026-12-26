use std::fs;
use std::path::Path;

use serde_json::{Value as Json, json};
use soma_render::math::{Vec2, Vec3};
use soma_render::scene::{
    Image, Input, Instance, Light, LightShape, MaterialGraph, MaterialId, MaterialSlots, Mesh,
    Normalization, OutputRef, Scene, SceneTime, Sidedness, TimeCode, Transform, UpAxis, Value,
    VertexData,
};
use soma_render_usd::{DiagnosticKind, ReadOptions, read_scene};

use crate::common::{data, findings};

const SCENES: [&str; 5] = [
    "geometry",
    "composition",
    "instances",
    "lights",
    "materials",
];

const TIMES: [&str; 2] = ["default", "12"];

const TOLERANCE: f64 = 1.0e-5;

fn options(time: &str) -> ReadOptions {
    let mut options = ReadOptions::default();
    if time != "default" {
        options.time = SceneTime::At(TimeCode::new(time.parse().unwrap()).unwrap());
    }
    options
}

fn check_format(extension: &str) {
    for name in SCENES {
        let expected = fs::read_to_string(data(&format!("scenes/{name}.json"))).unwrap();
        let expected: Json = serde_json::from_str(&expected).unwrap();
        for time in TIMES {
            let path = data(&format!("scenes/{name}.{extension}"));
            let outcome = read_scene(&path, &options(time)).unwrap();
            let place = format!("{name}.{extension} at {time}");
            compare(&place, &scene(&outcome.scene), &expected[time]);
        }
    }
}

#[test]
fn text_files_match_the_reference_implementation() {
    check_format("usda");
}

#[test]
fn binary_files_match_the_reference_implementation() {
    check_format("usdc");
}

#[test]
fn packages_match_the_reference_implementation() {
    check_format("usdz");
}

#[test]
fn supported_scenes_give_only_the_expected_warnings() {
    let check = |name: &str, unsupported: &[&str], no_default_value: &[&str]| {
        let path = data(&format!("scenes/{name}.usda"));
        let outcome = read_scene(path, &ReadOptions::default()).unwrap();
        assert!(outcome.dropped.is_none());
        let (without_value, others): (Vec<_>, Vec<_>) = findings(&outcome.diagnostics)
            .into_iter()
            .partition(|&(kind, _)| kind == DiagnosticKind::NoDefaultValue);
        assert_eq!(
            others,
            unsupported
                .iter()
                .map(|&prim| (DiagnosticKind::Unsupported, prim))
                .collect::<Vec<_>>(),
            "{name}"
        );
        assert_eq!(
            without_value,
            no_default_value
                .iter()
                .map(|&prim| (DiagnosticKind::NoDefaultValue, prim))
                .collect::<Vec<_>>(),
            "{name}"
        );
    };
    check(
        "geometry",
        &["/World/Blinking/Subdivided", "/World/Cube"],
        &["/World/Animated", "/World/Blinking"],
    );
    check("composition", &[], &["/World"]);
    check("instances", &[], &[]);
    check("materials", &[], &[]);
    let lights = [
        "/World/Orthographic",
        "/World/Panel",
        "/World/Angular",
        "/World/Disk",
        "/World/Point",
        "/World/Emissive",
    ];
    check("lights", &lights, &["/World/Main"]);
}

#[test]
fn placements_of_one_prototype_share_the_mesh_arrays() {
    let path = data("scenes/instances.usda");
    let scene = read_scene(path, &ReadOptions::default()).unwrap().scene;
    let mesh = |name: &str| {
        let (_, instance) = scene
            .instances()
            .find(|(_, instance)| &*instance.name == name)
            .unwrap();
        scene.object(instance.object).unwrap().mesh.points().clone()
    };
    let blue = mesh("/World/Blue/Inner/Tri");
    let nested = mesh("/World/Nested/Inner/Tri");
    assert!(std::sync::Arc::ptr_eq(&blue, &nested));
}

fn compare(place: &str, actual: &Json, expected: &Json) {
    match (actual, expected) {
        (Json::Number(a), Json::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            let scale = a.abs().max(b.abs()).max(1.0);
            assert!(
                (a - b).abs() <= TOLERANCE * scale,
                "{place}: {a} is not {b}"
            );
        }
        (Json::Array(a), Json::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{place}: {actual} is not {expected}");
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                compare(&format!("{place}[{index}]"), a, b);
            }
        }
        (Json::Object(a), Json::Object(b)) => {
            let keys = |map: &serde_json::Map<_, _>| map.keys().cloned().collect::<Vec<String>>();
            assert_eq!(keys(a), keys(b), "{place}");
            for (key, a) in a {
                compare(&format!("{place}.{key}"), a, &b[key]);
            }
        }
        _ => assert_eq!(actual, expected, "{place}"),
    }
}

fn scene(scene: &Scene) -> Json {
    let metadata = scene.metadata();
    json!({
        "up_axis": match metadata.up_axis {
            UpAxis::Y => "Y",
            UpAxis::Z => "Z",
        },
        "metres_per_unit": metadata.metres_per_unit,
        "time_codes_per_second": metadata.time_codes_per_second,
        "time_range": metadata.time_range,
        "instances": scene
            .instances()
            .map(|(_, item)| instance(scene, item))
            .collect::<Vec<_>>(),
        "lights": scene.lights().map(|(_, item)| light(item)).collect::<Vec<_>>(),
        "cameras": scene
            .cameras()
            .map(|(_, camera)| json!({
                "name": &*camera.name,
                "transform": transform(&camera.transform),
                "focal_length": camera.focal_length,
                "aperture": camera.aperture,
                "aperture_offset": camera.aperture_offset,
                "clipping_range": camera.clipping_range,
                "lens": camera.lens.map(|lens| [lens.f_stop, lens.focus_distance]),
            }))
            .collect::<Vec<_>>(),
    })
}

fn transform(transform: &Transform) -> Vec<f64> {
    let matrix = transform.matrix();
    [
        matrix.x_axis,
        matrix.y_axis,
        matrix.z_axis,
        matrix.translation,
    ]
    .concat()
}

fn instance(scene: &Scene, instance: &Instance) -> Json {
    let object = scene.object(instance.object).unwrap();
    json!({
        "name": &*instance.name,
        "element": instance.element,
        "transform": transform(&instance.transform),
        "mesh": mesh(&object.mesh),
        "materials": object
            .materials
            .iter()
            .map(|id| material(scene, *id))
            .collect::<Vec<_>>(),
    })
}

fn mesh(mesh: &Mesh) -> Json {
    let index = |index: u32| usize::try_from(index).unwrap();
    let corners: Vec<usize> = mesh
        .triangles()
        .iter()
        .flatten()
        .map(|&i| index(i))
        .collect();
    let positions: Vec<_> = corners.iter().map(|&i| vec3(mesh.points()[i])).collect();
    let slots = match mesh.material_slots() {
        MaterialSlots::Single => vec![0; mesh.triangles().len()],
        MaterialSlots::PerTriangle { slots, .. } => slots.to_vec(),
    };
    json!({
        "positions": positions,
        "source_faces": &**mesh.source_faces(),
        "normals": mesh.normals().map(|data| spread(data, &corners, vec3)),
        "uvs": mesh.uvs().map(|data| spread(data, &corners, vec2)),
        "slots": slots,
        "double_sided": mesh.sidedness() == Sidedness::Double,
    })
}

fn spread<T: Copy>(
    data: &VertexData<T>,
    corners: &[usize],
    convert: impl Fn(T) -> Vec<f32>,
) -> Vec<Vec<f32>> {
    match data {
        VertexData::PerPoint(values) => corners.iter().map(|&i| convert(values[i])).collect(),
        VertexData::PerCorner(values) => values.iter().map(|&value| convert(value)).collect(),
    }
}

fn vec2(vector: Vec2) -> Vec<f32> {
    vec![vector.x, vector.y]
}

fn vec3(vector: Vec3) -> Vec<f32> {
    vec![vector.x, vector.y, vector.z]
}

fn material(scene: &Scene, id: Option<MaterialId>) -> Json {
    id.map_or(Json::Null, |id| graph(&scene.material(id).unwrap().graph))
}

fn graph(graph: &MaterialGraph) -> Json {
    let output = |output: &OutputRef| {
        json!({
            "node": prim_name(&graph.nodes()[output.node].name),
            "output": &*output.output,
        })
    };
    let nodes: serde_json::Map<String, Json> = graph
        .nodes()
        .iter()
        .map(|node| {
            let inputs: serde_json::Map<String, Json> = node
                .inputs
                .iter()
                .map(|(name, input)| {
                    let input = match input {
                        Input::Value(input) => value(input),
                        Input::Connection(source) => output(source),
                    };
                    (name.to_string(), input)
                })
                .collect();
            let node_json = json!({ "definition": &*node.definition, "inputs": inputs });
            (prim_name(&node.name).to_owned(), node_json)
        })
        .collect();
    json!({ "surface": output(graph.surface()), "nodes": nodes })
}

fn prim_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

fn value(value: &Value) -> Json {
    match value {
        Value::Bool(value) => json!({ "bool": value }),
        Value::Int(value) => json!({ "int": value }),
        Value::Float(value) => json!({ "float": value }),
        Value::Vec2(value) => json!({ "vec2": vec2(*value) }),
        Value::Vec3(value) => json!({ "vec3": vec3(*value) }),
        Value::Vec4(value) => json!({ "vec4": [value.x, value.y, value.z, value.w] }),
        Value::Color(value) => json!({ "color": [value.r, value.g, value.b] }),
        Value::Text(value) => json!({ "text": &**value }),
        Value::Image(value) => json!({ "image": image(value) }),
        other => panic!("the test does not know {other:?}"),
    }
}

fn image(image: &Image) -> Json {
    let name = image.name.trim_end_matches(']');
    let name = Path::new(name).file_name().unwrap().to_str().unwrap();
    json!({ "name": name, "size": image.bytes.len() })
}

fn light(light: &Light) -> Json {
    let shape = match &light.shape {
        LightShape::Sphere { radius } => json!({ "sphere": radius }),
        LightShape::Rect { width, height } => json!({ "rect": [width, height] }),
        LightShape::Distant { angle_degrees } => json!({ "distant": angle_degrees }),
        LightShape::Dome { image: file } => json!({ "dome": file.as_ref().map(image) }),
        other => panic!("the test does not know {other:?}"),
    };
    let color = light.emission.color;
    json!({
        "name": &*light.name,
        "transform": transform(&light.transform),
        "shape": shape,
        "color": [color.r, color.g, color.b],
        "scale": light.emission.scale,
        "temperature": light.emission.temperature_kelvin,
        "normalize": light.emission.normalization == Normalization::BySize,
    })
}
