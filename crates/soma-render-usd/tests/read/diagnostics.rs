use openusd::sdf::{AssetPath, Layer};
use soma_render::math::{Vec2, Vec3, Vec4};
use soma_render::scene::{Input, SceneTime, TimeCode, UpAxis, Value, VertexData};
use soma_render_usd::{
    Diagnostic, DiagnosticKind, ErrorKind, ReadOptions, ReadOutcome, Severity, Strictness,
    read_scene,
};

use crate::common::{Files, TRIANGLE, findings, lenient, read_lenient};

fn check(content: &str, kind: DiagnosticKind, prim: &str, instances: usize) -> ReadOutcome {
    let outcome = read_lenient(content);
    assert_eq!(
        findings(&outcome.diagnostics),
        [(kind, prim)],
        "{content}: {:?}",
        outcome.diagnostics
    );
    assert_eq!(outcome.scene.instances().len(), instances, "{content}");
    outcome
}

fn mesh_with(changes: &str) -> String {
    format!("def Mesh \"M\" {{ uniform token subdivisionScheme = \"none\"\n{changes} }}")
}

#[test]
fn invalid_mesh_is_left_out() {
    let topology = "int[] faceVertexCounts = [3]\n int[] faceVertexIndices = [0, 1, 2]\n";
    let points = "point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]\n";
    let good = format!("{topology}{points}");
    let cases = [
        format!("{points} int[] faceVertexCounts = [3]\n int[] faceVertexIndices = [0, 1, 3]"),
        format!("{points} int[] faceVertexCounts = [3]\n int[] faceVertexIndices = [0, 1, -1]"),
        format!("{points} int[] faceVertexCounts = [-3]\n int[] faceVertexIndices = [0, 1, 2]"),
        format!("{points} int[] faceVertexCounts = [4]\n int[] faceVertexIndices = [0, 1, 2]"),
        format!(
            "{points} int[] faceVertexCounts = [2147483647, 2147483647, 2147483647]\n int[] faceVertexIndices = [0]"
        ),
        format!("{topology} point3f[] points = [(0, 0, 0), (1, 0, 0), (0, nan, 0)]"),
        format!("{topology} point3f[] points = [(0, 0, 0), (1, 0, 0), (0, inf, 0)]"),
        format!("{good} normal3f[] normals = [(0, 0, 1)]"),
        format!(
            "{good} texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"faceVarying\")\n int[] primvars:st:indices = [0, 0, 1]"
        ),
        format!(
            "{good} texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"faceVarying\")\n int[] primvars:st:indices = [0, 0, -1]"
        ),
        format!("{good} texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"vertex\")"),
        format!("{good} texCoord2f[] primvars:st = [(0, 0)] (interpolation = \"sideways\")"),
        format!("{good} uniform token orientation = \"sideways\""),
        format!(
            "{good} matrix4d xformOp:transform = ((1, 0, 0, 1), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))\n uniform token[] xformOpOrder = [\"xformOp:transform\"]"
        ),
        format!(
            "{good} double3 xformOp:translate = (1e300, 0, 0)\n uniform token[] xformOpOrder = [\"xformOp:translate\"]"
        ),
        format!(
            "{good} float3 xformOp:scale = (nan, 1, 1)\n uniform token[] xformOpOrder = [\"xformOp:scale\"]"
        ),
    ];
    for case in cases {
        check(&mesh_with(&case), DiagnosticKind::InvalidData, "/M", 0);
    }
}

#[test]
fn invalid_transform_leaves_out_the_whole_subtree() {
    let content = format!(
        "def Xform \"X\" {{ float3 xformOp:scale = (inf, 1, 1)\n uniform token[] xformOpOrder = [\"xformOp:scale\"]\n def Mesh \"M\" {{ {TRIANGLE} }} }}"
    );
    check(&content, DiagnosticKind::InvalidData, "/X", 0);
}

#[test]
fn unsupported_mesh_content_gives_a_warning_and_keeps_the_mesh() {
    let concave = mesh_with(
        "point3f[] points = [(0, 0, 0), (2, 0, 0), (0.1, 0.1, 0), (0, 2, 0)]\n int[] faceVertexCounts = [4]\n int[] faceVertexIndices = [0, 1, 2, 3]",
    );
    let cases = [
        concave,
        format!("def Mesh \"M\" {{ {TRIANGLE} int[] holeIndices = [0] }}"),
        format!("def Mesh \"M\" {{ {TRIANGLE} float[] primvars:st = [0, 0, 0] }}"),
        format!(
            "def Mesh \"M\" {{ {TRIANGLE} def GeomSubset \"S\" {{ uniform token elementType = \"face\" }} }}"
        )
        .replace("\"none\"", "\"loop\""),
    ];
    for case in cases {
        check(&case, DiagnosticKind::Unsupported, "/M", 1);
    }
}

#[test]
fn unsupported_shapes_are_skipped_with_a_warning() {
    for shape in ["Cube", "Sphere", "BasisCurves", "Points", "Volume"] {
        let content = format!("def {shape} \"S\" {{ }}");
        check(&content, DiagnosticKind::Unsupported, "/S", 0);
    }
}

#[test]
fn prims_that_can_draw_and_are_not_read_give_a_warning() {
    for prim in ["GenerativeProcedural", "MysteryShape"] {
        let content = format!("def {prim} \"P\" {{ def Mesh \"M\" {{ {TRIANGLE} }} }}");
        check(&content, DiagnosticKind::Unsupported, "/P", 1);
    }
}

#[test]
fn prims_that_draw_nothing_are_skipped_silently() {
    let types = [
        "",
        "Scope",
        "Xform",
        "Material",
        "Skeleton",
        "SkelAnimation",
        "BlendShape",
        "PhysicsScene",
        "PhysicsFixedJoint",
        "PhysicsCollisionGroup",
        "RenderSettings",
        "SpatialAudio",
        "Backdrop",
    ];
    for prim in types {
        let outcome = read_lenient(&format!("def {prim} \"P\" {{ }}"));
        assert_eq!(findings(&outcome.diagnostics), [], "{prim}");
    }
}

#[test]
fn ignored_camera_settings_are_named_only_when_they_differ() {
    let settings = [
        ("float4[] clippingPlanes = [(0, 0, 1, 0)]", "clippingPlanes"),
        ("float exposure = 1", "exposure"),
        ("float exposure:iso = 200", "exposure:iso"),
        ("float exposure:time = 0.5", "exposure:time"),
        ("float exposure:fStop = 2", "exposure:fStop"),
        ("float exposure:responsivity = 2", "exposure:responsivity"),
    ];
    for (setting, name) in settings {
        let content = format!("def Camera \"C\" {{ {setting} }}");
        let outcome = check(&content, DiagnosticKind::Unsupported, "/C", 0);
        let message = outcome.diagnostics[0].message();
        assert!(message.ends_with(&format!(": {name}")), "{message}");
        assert_eq!(outcome.scene.cameras().len(), 1);
    }
    let all = settings.map(|(setting, _)| setting).join("\n");
    let content = format!("def Camera \"C\" {{ {all} }}");
    check(&content, DiagnosticKind::Unsupported, "/C", 0);

    let defaults = "def Camera \"C\" { float4[] clippingPlanes = []\n float exposure = 0\n float exposure:iso = 100\n float exposure:time = 1\n float exposure:fStop = 1\n float exposure:responsivity = 1 }";
    assert_eq!(findings(&read_lenient(defaults).diagnostics), []);
}

fn model(name: &str, kind: &str, settings: &str, content: &str) -> String {
    format!(
        "def Xform \"{name}\" (prepend apiSchemas = [\"GeomModelAPI\"]\n kind = \"{kind}\") {{ {settings}\n {content} }}\n"
    )
}

const CARDS: &str = "uniform token model:drawMode = \"cards\"\n";
const APPLY: &str = "uniform bool model:applyDrawMode = true\n";
const DO_NOT_APPLY: &str = "uniform bool model:applyDrawMode = false\n";

#[test]
fn models_that_a_draw_mode_replaces_give_one_warning_for_the_read() {
    let mesh = format!("def Mesh \"M\" {{ {TRIANGLE} }}");
    let component = model("C", "component", "", &mesh);
    let without_api = "prepend apiSchemas = [\"GeomModelAPI\"]";
    let cases = [
        (model("C", "component", CARDS, &mesh), "/C"),
        (
            model("C", "component", CARDS, &mesh).replace("cards", "bounds"),
            "/C",
        ),
        (
            model("C", "component", CARDS, &mesh).replace("cards", "origin"),
            "/C",
        ),
        (
            model("C", "component", CARDS, &mesh).replace(without_api, ""),
            "/C",
        ),
        (model("G", "group", CARDS, &component), "/G/C"),
        (
            model("G", "group", &format!("{CARDS}{APPLY}"), &component),
            "/G",
        ),
        (
            model(
                "G",
                "group",
                CARDS,
                &model("C", "component", DO_NOT_APPLY, &mesh).replace(without_api, ""),
            ),
            "/G/C",
        ),
    ];
    for (content, prim) in cases {
        let outcome = check(&content, DiagnosticKind::Unsupported, prim, 1);
        let message = outcome.diagnostics[0].message();
        assert!(message.contains("number of models: 1,"), "{message}");
    }

    let second = model("D", "component", "", &mesh);
    let content = model("G", "assembly", CARDS, &format!("{component}{second}"));
    let outcome = check(&content, DiagnosticKind::Unsupported, "/G/C", 2);
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("number of models: 2,"), "{message}");
}

#[test]
fn draw_mode_that_replaces_nothing_gives_no_warning() {
    let mesh = format!("def Mesh \"M\" {{ {TRIANGLE} }}");
    let component = |settings: &str| model("C", "component", settings, &mesh);
    let cases = [
        component(""),
        component(APPLY),
        component(&CARDS.replace("cards", "default")),
        component(&CARDS.replace("cards", "inherited")),
        component(&format!("{CARDS}{DO_NOT_APPLY}")),
        model("G", "group", CARDS, &mesh),
        model("G", "group", CARDS, &component(DO_NOT_APPLY)),
        model(
            "G",
            "group",
            CARDS,
            &component(&CARDS.replace("cards", "default")),
        ),
        model("G", "subcomponent", &format!("{CARDS}{APPLY}"), &mesh),
        format!("def \"X\" {{ {} }}", component(CARDS)),
    ];
    for content in cases {
        let outcome = read_lenient(&content);
        assert_eq!(findings(&outcome.diagnostics), [], "{content}");
        assert_eq!(outcome.scene.instances().len(), 1, "{content}");
    }
}

const SKELETON: &str = r#"
    def Skeleton "Skel" {
        uniform token[] joints = ["a"]
        uniform matrix4d[] bindTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
        uniform matrix4d[] restTransforms = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 4, 1))]
    }
"#;
const BINDING: &str = "(prepend apiSchemas = [\"SkelBindingAPI\"])";
const BOUND: &str = "rel skel:skeleton = </R/Skel>\n";
const JOINTS: &str = "int[] primvars:skel:jointIndices = [0] (interpolation = \"constant\")\n float[] primvars:skel:jointWeights = [1] (interpolation = \"constant\")\n";
const BLEND_SHAPES: &str = "uniform token[] skel:blendShapes = [\"b\"]\n rel skel:blendShapeTargets = </R/G/M/b>\n def BlendShape \"b\" { }\n";

fn skinned(root: &str, group: &str, mesh: &str) -> String {
    format!(
        "def SkelRoot \"R\" {BINDING} {{ {root}\n {SKELETON}\n def Xform \"G\" {BINDING} {{ {group}\n def Mesh \"M\" {BINDING} {{ {TRIANGLE} {mesh} }} }} }}"
    )
}

#[test]
fn skinned_prim_gives_a_warning_wherever_the_binding_is_authored() {
    let cases = [
        skinned("", "", &format!("{JOINTS}{BOUND}")),
        skinned(BOUND, JOINTS, ""),
        skinned(&format!("{BOUND}{JOINTS}"), "", ""),
        skinned(BOUND, "", BLEND_SHAPES),
        skinned(&format!("{BOUND}{JOINTS}"), "", "")
            .replace("def Xform \"G\"", "def SkelRoot \"G\""),
    ];
    for content in cases {
        check(&content, DiagnosticKind::Unsupported, "/R/G/M", 1);
    }
}

#[test]
fn skeleton_that_moves_a_light_or_a_point_instancer_gives_a_warning() {
    let inherited = skinned(&format!("{BOUND}{JOINTS}"), "", "");
    for prim in ["SphereLight", "PointInstancer"] {
        let content = inherited
            .replace("def Mesh", &format!("def {prim}"))
            .replace(TRIANGLE, "int[] protoIndices = []");
        check(&content, DiagnosticKind::Unsupported, "/R/G/M", 0);
        let varying = content.replace("\"constant\"", "\"vertex\"");
        assert_eq!(findings(&read_lenient(&varying).diagnostics), [], "{prim}");
    }
}

#[test]
fn incomplete_skinning_data_gives_no_warning() {
    let inherited = skinned(&format!("{BOUND}{JOINTS}"), "", "");
    let cases = [
        skinned("", "", JOINTS),
        skinned(BOUND, "", ""),
        skinned(BOUND, "", "int[] primvars:skel:jointIndices = [0]"),
        skinned(BOUND, "", "uniform token[] skel:blendShapes = [\"b\"]"),
        skinned(BOUND, BLEND_SHAPES, ""),
        skinned(BOUND, "", &format!("{JOINTS} rel skel:skeleton = None")),
        skinned("rel skel:skeleton = </R/Missing>", "", JOINTS),
        inherited.replace("def SkelRoot", "def Xform"),
        inherited.replace("def Xform", "def"),
        inherited.replace(BINDING, ""),
    ];
    for content in cases {
        let outcome = read_lenient(&content);
        assert_eq!(findings(&outcome.diagnostics), [], "{content}");
        assert_eq!(outcome.scene.instances().len(), 1, "{content}");
    }
}

#[test]
fn skeleton_root_places_its_meshes() {
    let content = format!(
        "def SkelRoot \"R\" {{ double3 xformOp:translate = (5, 0, 0)\n uniform token[] xformOpOrder = [\"xformOp:translate\"]\n def Mesh \"M\" {{ {TRIANGLE} }} }}"
    );
    let outcome = read_lenient(&content);
    assert_eq!(outcome.diagnostics.len(), 0);
    let (_, instance) = outcome.scene.instances().next().unwrap();
    let [x, _, _] = instance.transform.matrix().translation;
    assert!((x - 5.0).abs() < 1.0e-12);
}

#[test]
fn singular_transform_skips_the_instance_with_a_warning() {
    let content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} float3 xformOp:scale = (1, 0, 1)\n uniform token[] xformOpOrder = [\"xformOp:scale\"] }}"
    );
    check(&content, DiagnosticKind::Unsupported, "/M", 0);
}

#[test]
fn invalid_face_subset_is_left_out() {
    let subset = |name: &str, faces: &str| {
        format!(
            "def GeomSubset \"{name}\" {{ uniform token elementType = \"face\"\n uniform token familyName = \"materialBind\"\n int[] indices = [{faces}] }}\n"
        )
    };
    for subsets in [
        subset("S", "1"),
        subset("S", "-1"),
        format!("{}{}", subset("First", "0"), subset("S", "0")),
    ] {
        let content = format!("def Mesh \"M\" {{ {TRIANGLE} {subsets} }}");
        check(&content, DiagnosticKind::InvalidData, "/M/S", 1);
    }
}

#[test]
fn material_subset_of_other_elements_is_ignored_with_a_warning() {
    let content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} def GeomSubset \"S\" {{ uniform token elementType = \"point\"\n uniform token familyName = \"materialBind\"\n int[] indices = [0] }} }}"
    );
    check(&content, DiagnosticKind::Unsupported, "/M/S", 1);
}

fn bound(material: &str) -> String {
    format!(
        "def Mesh \"M\" {{ {TRIANGLE} rel material:binding = </Mat> }}\ndef Material \"Mat\" {{ {material} }}"
    )
}

fn surface(inputs: &str) -> String {
    bound(&format!(
        "float inputs:a.connect = </Mat.inputs:b>\n float inputs:b.connect = </Mat.inputs:a>\n token outputs:surface.connect = </Mat/S.outputs:out>\n def Shader \"S\" {{ uniform token info:id = \"X\"\n token outputs:out\n {inputs} }}"
    ))
}

fn material_count(content: &str, kind: DiagnosticKind, prim: &str) -> usize {
    check(content, kind, prim, 1).scene.materials().len()
}

#[test]
fn broken_material_is_replaced_by_the_default_one() {
    let invalid = [
        surface("float inputs:x.connect = </Mat.inputs:a>"),
        surface("float inputs:x.connect = </Mat/S.outputs:out>"),
        surface("float inputs:x.connect = </Mat/Missing.outputs:out>"),
        bound(
            "token outputs:surface.connect = </Mat/S.outputs:out>\n def Shader \"S\" { token outputs:out }",
        ),
    ];
    for content in invalid {
        let count = material_count(&content, DiagnosticKind::InvalidData, "/Mat");
        assert_eq!(count, 0, "{content}");
    }
    let unsupported = [
        bound(""),
        bound(
            "token outputs:surface.connect = </Mat/S.outputs:out>\n def Shader \"S\" { uniform token info:implementationSource = \"sourceCode\"\n token outputs:out }",
        ),
    ];
    for content in unsupported {
        let count = material_count(&content, DiagnosticKind::Unsupported, "/Mat");
        assert_eq!(count, 0, "{content}");
    }
}

#[test]
fn unusable_material_input_is_left_out() {
    let cases = [
        ("double inputs:x = 1", DiagnosticKind::Unsupported),
        (
            "asset inputs:x = @./a.<UDIM>.png@",
            DiagnosticKind::Unsupported,
        ),
        (
            "asset inputs:x = @./missing.png@",
            DiagnosticKind::MissingAsset,
        ),
        ("float inputs:x = nan", DiagnosticKind::InvalidData),
    ];
    for (input, kind) in cases {
        let is_whole_material = kind == DiagnosticKind::InvalidData;
        let prim = if is_whole_material { "/Mat" } else { "/Mat/S" };
        let outcome = check(&surface(input), kind, prim, 1);
        let inputs: Vec<usize> = outcome
            .scene
            .materials()
            .flat_map(|(_, material)| material.graph.nodes())
            .map(|node| node.inputs.len())
            .collect();
        assert_eq!(inputs, if is_whole_material { vec![] } else { vec![0] });
    }
}

#[test]
fn other_colour_space_gives_a_warning_and_keeps_the_colour() {
    let content = surface("color3f inputs:x = (1, 0, 0) (colorSpace = \"lin_ap1_scene\")");
    let outcome = check(&content, DiagnosticKind::Unsupported, "/Mat/S", 1);
    let (_, material) = outcome.scene.materials().next().unwrap();
    assert!(matches!(
        material.graph.nodes()[0].inputs["x"],
        Input::Value(Value::Color(_))
    ));
}

fn png(name: &str, space: &str) -> String {
    format!("asset inputs:{name} = @./{name}.png@ (colorSpace = \"{space}\")\n")
}

#[test]
fn colour_spaces_of_images_give_one_warning_for_the_read() {
    let inputs = [
        png("raw", "raw"),
        png("a", "srgb_rec709_scene"),
        png("b", "lin_ap1_scene"),
        "asset inputs:again = @./a.png@ (colorSpace = \"srgb_rec709_scene\")\n".to_owned(),
    ]
    .concat();
    let files = Files::with_root(&format!(
        "{}\ndef DomeLight \"L\" {{ asset inputs:texture:file = @./dome.png@ (colorSpace = \"srgb_rec709_scene\") }}",
        surface(&inputs)
    ));
    for name in ["raw.png", "a.png", "b.png", "dome.png"] {
        std::fs::write(files.path(name), "").unwrap();
    }
    let outcome = files.read(&ReadOptions::default()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::Unsupported, "/Mat/S")]
    );
    let warning = &outcome.diagnostics[0];
    assert_eq!(warning.file(), Some(&*files.path("a.png")));
    let message = warning.message();
    assert!(message.contains("number of images: 3"), "{message}");
    assert!(message.contains("srgb_rec709_scene"), "{message}");
}

#[test]
fn several_connections_give_one_warning_for_each_prim() {
    let content = bound(
        "token outputs:surface.connect = </Mat/S.outputs:out>
        float inputs:shared.connect = [</Mat/A.outputs:out>, </Mat/B.outputs:out>]
        def Shader \"S\" { uniform token info:id = \"X\"
            token outputs:out
            float inputs:x.connect = [</Mat/A.outputs:out>, </Mat/B.outputs:out>]
            float inputs:y.connect = [</Mat/Missing.outputs:out>, </Mat/B.outputs:out>]
            float inputs:z.connect = </Mat.inputs:shared>
        }
        def Shader \"A\" { uniform token info:id = \"A\"
            float outputs:out
        }
        def Shader \"B\" { uniform token info:id = \"B\"
            float outputs:out
        }",
    );
    let outcome = read_lenient(&content);
    assert_eq!(
        findings(&outcome.diagnostics),
        [
            (DiagnosticKind::Unsupported, "/Mat"),
            (DiagnosticKind::Unsupported, "/Mat/S"),
        ]
    );
    let message = outcome.diagnostics[1].message();
    assert!(message.ends_with(": inputs:x, inputs:y"), "{message}");
    let (_, material) = outcome.scene.materials().next().unwrap();
    let nodes = material.graph.nodes();
    let source = |input: &str| match &nodes[0].inputs[input] {
        Input::Connection(output) => &*nodes[output.node].definition,
        Input::Value(_) => "",
    };
    assert_eq!(["x", "y", "z"].map(source), ["A", "B", "A"]);
}

#[test]
fn displacement_and_volume_outputs_give_one_warning_for_the_material() {
    let content = surface("").replace(
        "def Shader",
        "token outputs:displacement.connect = </Mat/S.outputs:out>\n token outputs:mtlx:volume.connect = </Mat/S.outputs:out>\n def Shader",
    );
    let outcome = check(&content, DiagnosticKind::Unsupported, "/Mat", 1);
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("outputs:displacement"), "{message}");
    assert!(message.contains("outputs:mtlx:volume"), "{message}");
    assert_eq!(outcome.scene.materials().len(), 1);
}

#[test]
fn missing_material_is_reported_once_for_the_first_user() {
    let content = format!(
        "def \"X\" {{ rel material:binding = </Missing>\n def Mesh \"A\" {{ {TRIANGLE} }}\n def Mesh \"B\" {{ {TRIANGLE} }} }}"
    );
    check(&content, DiagnosticKind::InvalidData, "/X/A", 2);
}

#[test]
fn several_errors_of_one_mesh_are_reported_and_keep_the_mesh() {
    let content = format!("def Mesh \"M\" {{ {TRIANGLE} float[] holeIndices = [0] }}").replace(
        "uniform token subdivisionScheme = \"none\"",
        "int subdivisionScheme = 1",
    );
    let outcome = read_lenient(&content);
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::InvalidData, "/M"); 2]
    );
    assert_eq!(outcome.scene.instances().len(), 1);
}

#[test]
fn invalid_light_or_camera_is_left_out() {
    let cases = [
        "def SphereLight \"L\" { float inputs:radius = -1 }",
        "def SphereLight \"L\" { float inputs:intensity = -1 }",
        "def SphereLight \"L\" { float inputs:exposure = inf }",
        "def DistantLight \"L\" { float inputs:angle = 361 }",
        "def Camera \"L\" { float focalLength = 0 }",
        "def Camera \"L\" { float fStop = -1 }",
        "def Camera \"L\" { float2 clippingRange = (2, 1) }",
        "def Camera \"L\" { token projection = \"sideways\" }",
        "def DomeLight_1 \"L\" { uniform token poleAxis = \"X\" }",
    ];
    for content in cases {
        let outcome = check(content, DiagnosticKind::InvalidData, "/L", 0);
        assert_eq!(outcome.scene.lights().len(), 0, "{content}");
        assert_eq!(outcome.scene.cameras().len(), 0, "{content}");
    }
}

#[test]
fn dome_light_without_its_image_is_left_out() {
    let content = "def DomeLight \"L\" { asset inputs:texture:file = @./missing.exr@ }";
    let outcome = check(content, DiagnosticKind::MissingAsset, "/L", 0);
    assert_eq!(outcome.scene.lights().len(), 0);
}

#[test]
fn ignored_light_settings_are_named_only_when_they_differ() {
    let content = "def SphereLight \"L\" { bool treatAsPoint = 1\n float inputs:diffuse = 1\n float inputs:specular = 0.5 }";
    let outcome = check(content, DiagnosticKind::Unsupported, "/L", 0);
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("treatAsPoint"), "{message}");
    assert!(message.contains("inputs:specular"), "{message}");
    assert!(!message.contains("inputs:diffuse"), "{message}");
    assert_eq!(outcome.scene.lights().len(), 1);
}

#[test]
fn each_ignored_light_setting_is_named() {
    let settings = [
        (
            "SphereLight",
            "asset inputs:shaping:ies:file = @./a.ies@",
            "inputs:shaping:ies:file",
        ),
        (
            "SphereLight",
            "asset inputs:shaping:ies:file.timeSamples = { 1: @./a.ies@ }",
            "inputs:shaping:ies:file",
        ),
        (
            "SphereLight",
            "float inputs:shaping:cone:angle = 30",
            "inputs:shaping:cone:angle",
        ),
        (
            "SphereLight",
            "bool inputs:shadow:enable = 0",
            "inputs:shadow:enable",
        ),
        (
            "SphereLight",
            "uniform bool collection:lightLink:includeRoot = 0",
            "collection:lightLink:includeRoot",
        ),
        (
            "SphereLight",
            "rel collection:shadowLink:excludes = </X>",
            "collection:shadowLink:excludes",
        ),
        ("SphereLight", "rel light:filters = </X>", "light:filters"),
        (
            "SphereLight",
            "float inputs:intensity.connect = </X.outputs:a>",
            "the connection of inputs:intensity",
        ),
        (
            "RectLight",
            "asset inputs:texture:file = @./a.png@",
            "inputs:texture:file",
        ),
        (
            "RectLight",
            "asset inputs:texture:file.timeSamples = { 1: @./a.png@ }",
            "inputs:texture:file",
        ),
        (
            "SphereLight",
            "float inputs:diffuse.timeSamples = { 1: 0 }",
            "inputs:diffuse",
        ),
        ("DomeLight", "rel portals = </X>", "portals"),
    ];
    for (light, setting, name) in settings {
        let content = format!(
            "def {light} \"L\" (prepend apiSchemas = [\"ShapingAPI\", \"ShadowAPI\"]) {{ {setting} }}"
        );
        let outcome = check(&content, DiagnosticKind::Unsupported, "/L", 0);
        let message = outcome.diagnostics[0].message();
        assert!(message.ends_with(&format!(": {name}")), "{message}");
        assert_eq!(outcome.scene.lights().len(), 1, "{setting}");
    }
    let unset = "def SphereLight \"L\" (prepend apiSchemas = [\"ShapingAPI\"]) { asset inputs:shaping:ies:file = @@ }";
    assert_eq!(findings(&read_lenient(unset).diagnostics), []);
}

fn instancer(changes: &str) -> String {
    format!(
        "def PointInstancer \"P\" {{ rel prototypes = </P/T>\n int[] protoIndices = [0, 0]\n point3f[] positions = [(0, 0, 0), (1, 0, 0)]\n {changes}\n def Mesh \"T\" {{ {TRIANGLE} }} }}"
    )
}

#[test]
fn invalid_point_instancer_is_left_out() {
    let valid = instancer("");
    assert_eq!(read_lenient(&valid).scene.instances().len(), 2);
    let cases = [
        valid.replace("[0, 0]", "[0, 1]"),
        valid.replace("[0, 0]", "[0, -1]"),
        valid.replace("[0, 0]", "[0, 0, 0]"),
        instancer("float3[] scales = [(1, 1, 1)]"),
        instancer("quath[] orientations = [(1, 0, 0, 0)]"),
        instancer("int64[] ids = [1, 2, 3]\n int64[] invisibleIds = [1]"),
        instancer("double3[] scales = [(1, 1, 1), (1, 1, 1)]"),
        instancer("float3[] scales.timeSamples = { 1: [(1, 1, 1), (1, 1, 1)] }"),
        valid.replace("int[] protoIndices = [0, 0]", ""),
        valid.replace("point3f[] positions = [(0, 0, 0), (1, 0, 0)]", ""),
        valid.replace("</P/T>", "</Missing>"),
    ];
    for content in cases {
        check(&content, DiagnosticKind::InvalidData, "/P", 0);
    }
}

#[test]
fn point_instancer_leaves_out_only_the_copies_without_a_valid_transform() {
    let singular = instancer("float3[] scales = [(1, 1, 1), (0, 1, 1)]");
    check(&singular, DiagnosticKind::Unsupported, "/P", 1);
    let invalid = instancer("float3[] scales = [(1, 1, 1), (nan, 1, 1)]");
    check(&invalid, DiagnosticKind::InvalidData, "/P", 1);
}

#[test]
fn left_out_copies_are_all_counted() {
    let content = instancer("float3[] scales = [(0, 1, 1), (0, 1, 1)]");
    let outcome = check(&content, DiagnosticKind::Unsupported, "/P", 0);
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("number of copies: 2)"), "{message}");
}

#[test]
fn left_out_copies_are_counted_once_for_a_prototype_with_several_meshes() {
    let meshes: String = ["A", "B", "C"]
        .map(|name| format!("def Mesh \"{name}\" {{ {TRIANGLE} }}\n"))
        .concat();
    let group = format!("\ndef Xform \"G\" {{ {meshes} }}");
    let cases = [
        ("(0, 1, 1)", DiagnosticKind::Unsupported, "no inverse"),
        ("(nan, 1, 1)", DiagnosticKind::InvalidData, "not finite"),
    ];
    for (scale, kind, cause) in cases {
        let content = instancer(&format!("float3[] scales = [(1, 1, 1), {scale}]"))
            .replace("</P/T>", "</G>")
            + &group;
        let outcome = check(&content, kind, "/P", 6);
        let message = outcome.diagnostics[0].message();
        assert!(message.contains("number of copies: 1)"), "{message}");
        assert!(message.contains(cause), "{message}");
    }
}

#[test]
fn point_instancer_in_itself_is_a_cycle() {
    let content = instancer(&format!("def Mesh \"Extra\" {{ {TRIANGLE} }}"))
        .replace("rel prototypes = </P/T>", "rel prototypes = [</P/T>, </P>]")
        .replace("[0, 0]", "[0, 1]");
    check(&content, DiagnosticKind::InstancerCycle, "/P", 1);
}

#[test]
fn light_in_a_prototype_is_unsupported() {
    let content = instancer("").replace("</P/T>", "</G>")
        + &format!(
            "\ndef Xform \"G\" {{ token visibility = \"inherited\"\n def SphereLight \"L\" {{ }}\n def Mesh \"M\" {{ {TRIANGLE} }} }}"
        );
    let outcome = read_lenient(&content);
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::Unsupported, "/G/L")]
    );
    assert_eq!(outcome.scene.instances().len(), 3);
    assert_eq!(outcome.scene.lights().len(), 1);
}

#[test]
fn reference_cycle_is_a_composition_problem() {
    let outcome =
        read_lenient("def \"A\" (references = </B>) { }\ndef \"B\" (references = </A>) { }");
    assert_ne!(outcome.diagnostics.len(), 0);
    for diagnostic in &outcome.diagnostics {
        assert_eq!(diagnostic.kind(), DiagnosticKind::Composition);
        assert_eq!(diagnostic.severity(), Severity::Error);
        assert!(diagnostic.file().is_some());
    }
}

#[test]
fn materialx_file_is_unsupported_and_covers_its_materials() {
    let files = Files::with_root(&format!(
        "def \"Looks\" (references = @./look.mtlx@) {{ }}\ndef Mesh \"M\" {{ {TRIANGLE} rel material:binding = </Looks/Material/Gold> }}"
    ));
    std::fs::write(files.path("look.mtlx"), "<materialx version=\"1.39\"/>").unwrap();
    let outcome = files.read(&ReadOptions::default()).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::Unsupported, "/Looks")]
    );
    assert_eq!(
        outcome.diagnostics[0].file(),
        Some(&*files.path("look.mtlx"))
    );
    assert_eq!(outcome.scene.instances().len(), 1);

    let look = "def \"Looks\" (references = @./look.mtlx@) { }";
    let sublayer = "(\n subLayers = [@./look.mtlx@]\n)";
    let unsupported = |prim| (DiagnosticKind::Unsupported, prim);
    let missing = (DiagnosticKind::InvalidData, "/M");
    for (content, expected) in [
        (look, vec![unsupported("/Looks"), missing]),
        (sublayer, vec![unsupported("")]),
    ] {
        let mesh = format!("def Mesh \"M\" {{ {TRIANGLE} rel material:binding = </Missing> }}");
        files.write("root.usda", &format!("{content}\n{mesh}"));
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(findings(&outcome.diagnostics), expected);
        assert_eq!(outcome.scene.instances().len(), 1);
    }
}

#[test]
fn reference_that_does_not_compose_is_a_composition_problem() {
    let files = Files::new();
    files.write("p.usda", "def \"P\" { }");
    for target in ["@./p.usda@", "@./p.usda@</Missing>", "@`${UNDEFINED`@"] {
        files.write(
            "root.usda",
            &format!("def \"R\" (references = {target}) {{ }}"),
        );
        let outcome = files.read(&lenient()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::Composition, "/R")],
            "{target}"
        );
        let error = files.read(&ReadOptions::default()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidScene, "{target}");
    }
}

#[test]
fn stage_metadata_of_the_wrong_type_is_invalid() {
    let names = [
        "upAxis",
        "metersPerUnit",
        "timeCodesPerSecond",
        "framesPerSecond",
        "startTimeCode",
        "endTimeCode",
    ];
    for name in names {
        let files = Files::new();
        let path = files.path("root.usdc");
        let mut layer = Layer::new_anonymous("root.usda");
        layer
            .edit(|layer| {
                layer.pseudo_root_mut()?.set(name, AssetPath::new("x"));
                Ok(())
            })
            .unwrap();
        layer.export(path.to_str().unwrap()).unwrap();
        let outcome = read_scene(&path, &lenient()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::InvalidData, "")],
            "{name}"
        );
        let message = outcome.diagnostics[0].message();
        assert!(message.contains(name), "{message}");
    }
}

#[test]
fn invalid_stage_metadata_falls_back_to_the_defaults() {
    let files = Files::with_root("");
    std::fs::write(
        files.root(),
        "#usda 1.0\n(\n upAxis = \"X\"\n metersPerUnit = -1\n timeCodesPerSecond = 0\n startTimeCode = 5\n endTimeCode = 1\n)\n",
    )
    .unwrap();
    let outcome = files.read(&lenient()).unwrap();
    let kinds: Vec<_> = outcome.diagnostics.iter().map(Diagnostic::kind).collect();
    assert_eq!(kinds, [DiagnosticKind::InvalidData; 4]);
    let metadata = outcome.scene.metadata();
    assert_eq!(metadata.time_range, None);
    assert_eq!(metadata.up_axis, UpAxis::Y);
    assert!((metadata.time_codes_per_second - 24.0).abs() < 1.0e-12);
    assert!((metadata.metres_per_unit - 0.01).abs() < 1.0e-12);
}

#[test]
fn strict_read_fails_with_all_the_problems_of_the_scene() {
    let files = Files::with_root(
        "def SphereLight \"A\" { float inputs:radius = -1 }\ndef Cube \"B\" { }\ndef Camera \"C\" { float focalLength = 0 }",
    );
    let error = files.read(&ReadOptions::default()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidScene);
    assert_eq!(
        findings(error.diagnostics()),
        [
            (DiagnosticKind::InvalidData, "/A"),
            (DiagnosticKind::Unsupported, "/B"),
            (DiagnosticKind::InvalidData, "/C"),
        ]
    );
    let text = error.to_string();
    assert!(text.contains("root.usda"), "{text}");
    assert!(text.contains("2 errors"), "{text}");
}

#[test]
fn strict_read_fails_when_only_a_dropped_diagnostic_is_an_error() {
    let files =
        Files::with_root("def Cube \"A\" { }\ndef SphereLight \"B\" { float inputs:radius = -1 }");
    let mut options = ReadOptions::default();
    options.limits.max_diagnostics = 1;
    let error = files.read(&options).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidScene);
    assert_eq!(error.diagnostics().len(), 1);
    let dropped = error.dropped().unwrap();
    assert_eq!(dropped.count.get(), 1);
    assert_eq!(dropped.highest_severity, Severity::Error);

    options.strictness = Strictness::Lenient;
    let outcome = files.read(&options).unwrap();
    assert_eq!(outcome.dropped, Some(dropped));
}

const SAMPLED: [(&str, &str); 3] = [
    ("point3f[] points", "[(0, 0, 0), (1, 0, 0), (0, 1, 0)]"),
    ("int[] faceVertexCounts", "[3]"),
    ("int[] faceVertexIndices", "[0, 1, 2]"),
];

#[test]
fn mesh_without_a_value_for_an_array_is_left_out() {
    let mesh = format!("def Mesh \"M\" {{ {TRIANGLE} }}");
    for (array, value) in SAMPLED {
        let authored = format!("{array} = {value}");
        assert!(mesh.contains(&authored));
        for (change, cause) in [
            (String::new(), "has no value"),
            (format!("{array} = None"), "has no value"),
            (
                format!("{array}.timeSamples = {{ 1: {value} }}"),
                "the option time",
            ),
        ] {
            let outcome = check(
                &mesh.replace(&authored, &change),
                DiagnosticKind::InvalidData,
                "/M",
                0,
            );
            let message = outcome.diagnostics[0].message();
            assert!(message.contains(cause), "{message}");
        }
    }
}

#[test]
fn array_with_only_time_samples_is_read_at_a_time() {
    let mut mesh = format!("def Mesh \"M\" {{ {TRIANGLE} }}");
    for (array, value) in SAMPLED {
        mesh = mesh.replace(
            &format!("{array} = {value}"),
            &format!("{array}.timeSamples = {{ 1: {value} }}"),
        );
    }
    let mut options = ReadOptions::default();
    options.time = SceneTime::At(TimeCode::new(1.0).unwrap());
    let outcome = Files::with_root(&mesh).read(&options).unwrap();
    assert_eq!(findings(&outcome.diagnostics), []);
    assert_eq!(outcome.scene.instances().len(), 1);
}

#[test]
fn empty_arrays_are_valid() {
    let mesh = mesh_with(
        "point3f[] points = []\n int[] faceVertexCounts = []\n int[] faceVertexIndices = []",
    );
    let instancer = "def PointInstancer \"P\" { int[] protoIndices = [] }";
    let animated = format!(
        "def Mesh \"M\" {{ {TRIANGLE} int[] holeIndices = []\n int[] holeIndices.timeSamples = {{ 1: [0] }} }}"
    );
    for content in [&*mesh, instancer, &*animated] {
        let outcome = read_lenient(content);
        assert_eq!(findings(&outcome.diagnostics), [], "{content}");
    }
}

#[test]
fn optional_values_with_only_time_samples_are_reported() {
    let mesh = |more: &str| format!("def Mesh \"M\" {{ {TRIANGLE} {more} }}");
    let subset = "def GeomSubset \"S\" { uniform token familyName = \"materialBind\"\n int[] indices.timeSamples = { 1: [0] } }";
    let cases = [
        (
            mesh("normal3f[] normals.timeSamples = { 1: [(0, 0, 1)] }"),
            "/M",
            0,
        ),
        (
            mesh("texCoord2f[] primvars:st.timeSamples = { 1: [(0, 0)] }"),
            "/M",
            0,
        ),
        (mesh("int[] holeIndices.timeSamples = { 1: [0] }"), "/M", 1),
        (mesh(subset), "/M/S", 1),
        (
            surface("float inputs:x.timeSamples = { 1: 1 }"),
            "/Mat/S",
            1,
        ),
        (
            "def DomeLight \"L\" { asset inputs:texture:file.timeSamples = { 1: @./a.png@ } }"
                .to_owned(),
            "/L",
            0,
        ),
    ];
    for (content, prim, instances) in cases {
        let outcome = check(&content, DiagnosticKind::InvalidData, prim, instances);
        let message = outcome.diagnostics[0].message();
        assert!(message.contains("the option time"), "{message}");
    }
}

#[test]
fn visibility_of_the_wrong_type_is_reported_and_ignored() {
    let content = format!("def Mesh \"M\" {{ {TRIANGLE} string visibility = \"invisible\" }}");
    check(&content, DiagnosticKind::InvalidData, "/M", 1);
}

#[test]
fn material_subsets_apply_in_a_prototype_that_is_a_class() {
    let content = format!(
        "def PointInstancer \"P\" {{ rel prototypes = </_T>\n int[] protoIndices = [0]\n point3f[] positions = [(0, 0, 0)] }}
        class Mesh \"_T\" {{ {TRIANGLE}
            def GeomSubset \"S\" (prepend apiSchemas = [\"MaterialBindingAPI\"]) {{
                uniform token familyName = \"materialBind\"
                int[] indices = [0]
                rel material:binding = </Mat>
            }}
            over GeomSubset \"Undefined\" {{ uniform token familyName = \"materialBind\"\n int[] indices = [0] }}
        }}
        def Material \"Mat\" {{ token outputs:surface.connect = </Mat/S.outputs:out>
            def Shader \"S\" {{ uniform token info:id = \"X\"\n token outputs:out }}
        }}"
    );
    let outcome = read_lenient(&content);
    assert_eq!(findings(&outcome.diagnostics), []);
    let (_, object) = outcome.scene.objects().next().unwrap();
    assert_eq!(object.materials.len(), 1);
    assert!(object.materials[0].is_some());
}

#[test]
fn prototype_inherits_from_its_ancestors() {
    let prototype = |scope: &str| {
        instancer("").replace("</P/T>", "</G/S/T>")
            + &format!(
                "\n{}",
                scope.replace("MESH", &format!("def Mesh \"T\" {{ {TRIANGLE} }}"))
            )
    };
    let guide =
        prototype("def Scope \"G\" { token purpose = \"guide\"\n def Scope \"S\" { MESH } }");
    let outcome = read_lenient(&guide);
    assert_eq!(findings(&outcome.diagnostics), []);
    assert_eq!(outcome.scene.instances().len(), 0);

    let hidden = |content: String| content.replace("def Xform \"G\"", "class Xform \"G\"");
    let skinned = hidden(prototype(&format!(
        "def Xform \"G\" {{ def SkelRoot \"S\" {BINDING} {{ rel skel:skeleton = </G/S/Skel>\n {JOINTS} {SKELETON} MESH }} }}"
    )));
    check(&skinned, DiagnosticKind::Unsupported, "/G/S/T", 2);

    let replaced = hidden(prototype(&model(
        "G",
        "group",
        CARDS,
        &model("S", "component", "", "MESH"),
    )));
    let outcome = read_lenient(&replaced);
    assert_eq!(findings(&outcome.diagnostics), []);
    assert_eq!(outcome.scene.instances().len(), 2);

    let undefined = instancer("").replace(
        "def Mesh \"T\"",
        "def Scope \"T\" { over Mesh \"Undefined\"",
    ) + "}";
    let outcome = read_lenient(&undefined);
    assert_eq!(findings(&outcome.diagnostics), []);
    assert_eq!(outcome.scene.instances().len(), 0);
}

#[test]
fn skinning_gives_one_warning_for_native_instances_and_none_for_an_invalid_mesh() {
    let root = skinned(&format!("{BOUND}{JOINTS}"), "", "");
    let shared = root
        .replace("def SkelRoot \"R\"", "class SkelRoot \"_R\"")
        .replace("</R/", "</_R/")
        + "\ndef \"A\" (instanceable = true\n references = </_R>) { }\ndef \"B\" (instanceable = true\n references = </_R>) { }";
    check(&shared, DiagnosticKind::Unsupported, "/A/G/M", 2);
    let invalid = root.replace("[0, 1, 2]", "[0, 1, 3]");
    check(&invalid, DiagnosticKind::InvalidData, "/R/G/M", 0);
}

#[test]
fn half_and_double_precision_values_are_read() {
    let content = format!(
        "def Mesh \"D\" {{ {TRIANGLE}
            normal3d[] normals = [(0.25, 0.5, 1)] (interpolation = \"constant\")
            texCoord2d[] primvars:st = [(0.25, 0.5)] (interpolation = \"constant\") }}
        def Mesh \"H\" {{ {TRIANGLE}
            normal3h[] primvars:normals = [(0.25, 0.5, 1)] (interpolation = \"constant\")
            texCoord2h[] primvars:st = [(0.25, 0.5)] (interpolation = \"constant\") }}
        {}",
        surface(
            "double2 inputs:d2 = (1, 2)\n double3 inputs:d3 = (1, 2, 3)\n double4 inputs:d4 = (1, 2, 3, 4)\n half2 inputs:h2 = (1, 2)\n half3 inputs:h3 = (1, 2, 3)\n half4 inputs:h4 = (1, 2, 3, 4)"
        )
    )
    .replace("point3f[] points", "point3d[] points");
    let outcome = Files::with_root(&content)
        .read(&ReadOptions::default())
        .unwrap();
    assert_eq!(findings(&outcome.diagnostics), []);
    for (_, object) in outcome
        .scene
        .objects()
        .filter(|(_, object)| &*object.name != "/M")
    {
        let Some(VertexData::PerPoint(normals)) = object.mesh.normals() else {
            panic!("{} has no normals", object.name);
        };
        assert_eq!(
            normals[0],
            Vec3 {
                x: 0.25,
                y: 0.5,
                z: 1.0
            }
        );
        let Some(VertexData::PerPoint(uvs)) = object.mesh.uvs() else {
            panic!("{} has no UV coordinates", object.name);
        };
        assert_eq!(uvs[0], Vec2 { x: 0.25, y: 0.5 });
        assert_eq!(
            object.mesh.points()[1],
            Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0
            }
        );
    }
    let (_, material) = outcome.scene.materials().next().unwrap();
    let inputs = &material.graph.nodes()[0].inputs;
    let [x, y, z, w] = [1.0, 2.0, 3.0, 4.0];
    for precision in ["d", "h"] {
        for (size, expected) in [
            (2, Value::Vec2(Vec2 { x, y })),
            (3, Value::Vec3(Vec3 { x, y, z })),
            (4, Value::Vec4(Vec4 { x, y, z, w })),
        ] {
            let input = &inputs[&*format!("{precision}{size}")];
            assert_eq!(input, &Input::Value(expected));
        }
    }
}

#[test]
fn values_of_the_wrong_type_are_invalid() {
    let cases = [
        "def SphereLight \"L\" { string inputs:radius = \"1\" }",
        "def SphereLight \"L\" { int inputs:normalize = 1 }",
        "def Camera \"L\" { string projection = \"perspective\" }",
        "def Camera \"L\" { float3 clippingRange = (1, 2, 3) }",
        "def DomeLight \"L\" { string inputs:texture:file = \"a.png\" }",
        "def SphereLight \"L\" { float2 inputs:color = (1, 1) }",
    ];
    for content in cases {
        check(content, DiagnosticKind::InvalidData, "/L", 0);
    }
    let mesh = format!("def Mesh \"M\" {{ {TRIANGLE} }}")
        .replace("int[] faceVertexCounts", "float[] faceVertexCounts");
    check(&mesh, DiagnosticKind::InvalidData, "/M", 0);
}

#[test]
fn pole_along_z_turns_the_dome() {
    let read = |pole: &str| {
        let content = format!("def DomeLight_1 \"L\" {{ uniform token poleAxis = \"{pole}\" }}");
        let outcome = check_silent(&content);
        let (_, light) = outcome.scene.lights().next().unwrap();
        light.transform.matrix().y_axis
    };
    assert_eq!(
        read("Y").map(f64::to_bits),
        [0.0, 1.0, 0.0].map(f64::to_bits)
    );
    assert_eq!(
        read("Z").map(f64::to_bits),
        [0.0, 0.0, 1.0].map(f64::to_bits)
    );
}

fn check_silent(content: &str) -> ReadOutcome {
    let outcome = read_lenient(content);
    assert_eq!(findings(&outcome.diagnostics), [], "{content}");
    outcome
}

fn read_at(content: &str, time: f64) -> ReadOutcome {
    let mut options = ReadOptions::default();
    options.time = SceneTime::At(TimeCode::new(time).unwrap());
    let outcome = Files::with_root(content).read(&options).unwrap();
    assert_eq!(findings(&outcome.diagnostics), [], "{content}");
    outcome
}

fn check_missed_samples(content: &str, prim: &str, names: &str) -> ReadOutcome {
    let outcome = Files::with_root(content)
        .read(&ReadOptions::default())
        .unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::NoDefaultValue, prim)],
        "{content}"
    );
    assert_eq!(outcome.diagnostics[0].severity(), Severity::Warning);
    let message = outcome.diagnostics[0].message();
    assert!(message.contains("the option time"), "{message}");
    assert!(message.ends_with(&format!(": {names}")), "{message}");
    outcome
}

fn is_close(found: impl Into<f64>, expected: f64) -> bool {
    (found.into() - expected).abs() < 1.0e-6
}

#[test]
fn light_with_only_time_samples_gives_one_warning_and_keeps_the_defaults() {
    let light = "def SphereLight \"L\" { float inputs:intensity.timeSamples = { 1: 5 }\n float inputs:exposure.timeSamples = { 1: 0 }\n float inputs:radius = 2 }";
    let scale = |outcome: &ReadOutcome| outcome.scene.lights().next().unwrap().1.emission.scale;
    let outcome = check_missed_samples(light, "/L", "inputs:exposure, inputs:intensity");
    assert!(is_close(scale(&outcome), 1.0));
    assert!(is_close(scale(&read_at(light, 1.0)), 5.0));
}

#[test]
fn camera_with_only_time_samples_gives_a_warning_and_keeps_the_default() {
    let camera = "def Camera \"C\" { float focalLength.timeSamples = { 1: 20 } }";
    let length = |outcome: &ReadOutcome| outcome.scene.cameras().next().unwrap().1.focal_length;
    let outcome = check_missed_samples(camera, "/C", "focalLength");
    assert!(is_close(length(&outcome), 5.0));
    assert!(is_close(length(&read_at(camera, 1.0)), 2.0));
}

const MOVED: &str = "double3 xformOp:translate.timeSamples = { 1: (5, 0, 0) }\n uniform token[] xformOpOrder = [\"xformOp:translate\"]\n";

fn first_x(outcome: &ReadOutcome) -> f64 {
    let (_, instance) = outcome.scene.instances().next().unwrap();
    instance.transform.matrix().translation[0]
}

#[test]
fn transform_with_only_time_samples_gives_a_warning_and_moves_nothing() {
    let content = format!("def Xform \"X\" {{ {MOVED} def Mesh \"M\" {{ {TRIANGLE} }} }}");
    let outcome = check_missed_samples(&content, "/X", "xformOp:translate");
    assert!(is_close(first_x(&outcome), 0.0));
    assert!(is_close(first_x(&read_at(&content, 1.0)), 5.0));
}

#[test]
fn animated_mesh_gives_a_warning_only_for_attributes_without_a_default() {
    let content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} {MOVED} token visibility.timeSamples = {{ 1: \"inherited\" }}\n point3f[] points.timeSamples = {{ 1: [(0, 0, 1), (1, 0, 1), (0, 1, 1)] }} }}"
    );
    let outcome = check_missed_samples(&content, "/M", "visibility, xformOp:translate");
    assert_eq!(outcome.scene.instances().len(), 1);
    assert!(is_close(first_x(&read_at(&content, 1.0)), 5.0));

    let with_defaults = content
        .replace(
            MOVED,
            &format!("double3 xformOp:translate = (3, 0, 0)\n {MOVED}"),
        )
        .replace(
            "token visibility.",
            "token visibility = \"inherited\"\n token visibility.",
        );
    let outcome = check_silent(&with_defaults);
    assert!(is_close(first_x(&outcome), 3.0));
}

#[test]
fn missed_time_samples_of_native_instances_are_reported_once_and_can_be_dropped() {
    let content = format!(
        "class Xform \"_c\" {{ def Mesh \"M\" {{ {TRIANGLE} {MOVED} }} }}\ndef \"A\" (instanceable = true\n references = </_c>) {{ }}\ndef \"B\" (instanceable = true\n references = </_c>) {{ }}\n"
    );
    let outcome = check_missed_samples(&content, "/A/M", "xformOp:translate");
    assert_eq!(outcome.scene.instances().len(), 2);

    let mut options = ReadOptions::default();
    options.limits.max_diagnostics = 1;
    let outcome = Files::with_root(&format!("{content} def Xform \"X\" {{ {MOVED} }}"))
        .read(&options)
        .unwrap();
    assert_eq!(outcome.diagnostics.len(), 1);
    let dropped = outcome.dropped.unwrap();
    assert_eq!(dropped.count.get(), 1);
    assert_eq!(dropped.highest_severity, Severity::Warning);
}

#[test]
fn face_counts_that_do_not_match_the_indices_do_not_reach_the_limit_on_memory() {
    let mesh = "def Mesh \"M\" { point3f[] points = [(0, 0, 0)]\n int[] faceVertexCounts = [2147483647]\n int[] faceVertexIndices = [0, 0, 0] }";
    check(mesh, DiagnosticKind::InvalidData, "/M", 0);
}

#[test]
fn material_subset_with_a_family_of_the_wrong_type_is_reported() {
    let content = format!(
        "def Mesh \"M\" {{ {TRIANGLE} def GeomSubset \"S\" {{ uniform string familyName = \"materialBind\"\n int[] indices = [0] }} }}"
    );
    check(&content, DiagnosticKind::InvalidData, "/M/S", 1);
}

#[test]
fn ignored_camera_setting_with_only_time_samples_is_named() {
    let camera = "def Camera \"C\" { float exposure.timeSamples = { 1: 3 } }";
    let outcome = check(camera, DiagnosticKind::Unsupported, "/C", 0);
    let message = outcome.diagnostics[0].message();
    assert!(message.ends_with(": exposure"), "{message}");
}

#[test]
fn draw_mode_with_only_time_samples_gives_a_warning() {
    let model = |settings: &str| {
        format!(
            "def Xform \"M\" (kind = \"component\"\n prepend apiSchemas = [\"GeomModelAPI\"]) {{ {settings} }}"
        )
    };
    let bounds = "uniform token model:drawMode = \"bounds\"";
    let applied = model(&format!(
        "{bounds}\n uniform bool model:applyDrawMode.timeSamples = {{ 1: 1 }}"
    ));
    check_missed_samples(&applied, "/M", "model:applyDrawMode");
    let mode = model("uniform token model:drawMode.timeSamples = { 1: \"bounds\" }");
    check_missed_samples(&mode, "/M", "model:drawMode");
    for kind in ["subcomponent", "component"] {
        let content = mode.replace("component", kind);
        let parent = format!("def Xform \"G\" (kind = \"component\") {{ {content} }}");
        check_silent(&parent);
    }

    let group = applied.replace("component", "group");
    let mut options = ReadOptions::default();
    options.time = SceneTime::At(TimeCode::new(1.0).unwrap());
    let outcome = Files::with_root(&group).read(&options).unwrap();
    assert_eq!(
        findings(&outcome.diagnostics),
        [(DiagnosticKind::Unsupported, "/M")]
    );
    read_at(&mode, 1.0);
}

#[test]
fn ids_of_another_length_are_accepted_when_no_copy_is_masked() {
    let outcome = check_silent(&instancer("int64[] ids = [1, 2, 3]"));
    assert_eq!(outcome.scene.instances().len(), 2);
}

#[test]
fn blocked_default_counts_as_no_default() {
    let mesh = format!(
        "def Mesh \"M\" {{ {TRIANGLE} normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1)]\n normal3f[] primvars:normals = None }}"
    );
    let outcome = check_silent(&mesh);
    let (_, object) = outcome.scene.objects().next().unwrap();
    assert!(object.mesh.normals().is_some());
    let light = "def SphereLight \"L\" { float inputs:intensity = None\n float inputs:intensity.timeSamples = { 1: 5 } }";
    check_missed_samples(light, "/L", "inputs:intensity");
}

#[test]
fn samples_without_a_value_count_as_nothing() {
    for samples in ["{ }", "{ 1: None }"] {
        let mesh =
            format!("def Mesh \"M\" {{ {TRIANGLE} normal3f[] normals.timeSamples = {samples} }}");
        let outcome = check_silent(&mesh);
        assert_eq!(outcome.scene.instances().len(), 1);
        let light = format!(
            "def SphereLight \"L\" {{ float inputs:intensity.timeSamples = {samples}\n float inputs:diffuse.timeSamples = {samples} }}"
        );
        check_silent(&light);
        let weights = format!("float[] primvars:skel:jointWeights.timeSamples = {samples}");
        check_silent(&skinned(
            BOUND,
            "",
            &format!("int[] primvars:skel:jointIndices = [0]\n {weights}"),
        ));
    }
}

#[test]
fn skinning_data_with_only_time_samples_gives_a_warning() {
    let samples = JOINTS.replace(
        "jointWeights = [1]",
        "jointWeights.timeSamples = { 1: [1] }",
    );
    let samples = samples.replacen(" (interpolation = \"constant\")\n", "\n", 2);
    check(
        &skinned(BOUND, "", &samples),
        DiagnosticKind::Unsupported,
        "/R/G/M",
        1,
    );
}

#[test]
fn samples_in_a_stronger_layer_do_not_hide_a_weaker_default() {
    let content = "class SphereLight \"_l\" { float inputs:intensity = 3 }\ndef SphereLight \"L\" (references = </_l>) { float inputs:intensity.timeSamples = { 1: 5 } }";
    let outcome = check_silent(content);
    let scale = outcome.scene.lights().next().unwrap().1.emission.scale;
    assert!(is_close(scale, 3.0));
}

#[test]
fn value_clips_without_a_default_give_a_warning() {
    let clips = "def SphereLight \"L\" (clips = { dictionary default = { asset[] assetPaths = [@./clip.usda@]\n string primPath = \"/L\"\n double2[] active = [(0, 0)]\n double2[] times = [(0, 0), (1, 1)]\n asset manifestAssetPath = @./clip.usda@ } }) { float inputs:radius = 2 }";
    let over_blocked_default =
        clips.replace("(clips", "(references = @./blocked.usda@</L>\n clips");
    for content in [clips, &over_blocked_default] {
        let files = Files::with_root(content);
        files.write(
            "clip.usda",
            "def SphereLight \"L\" { float inputs:intensity.timeSamples = { 0: 5, 1: 5 } }",
        );
        files.write(
            "blocked.usda",
            "def SphereLight \"L\" { float inputs:intensity = None }",
        );
        let outcome = files.read(&ReadOptions::default()).unwrap();
        assert_eq!(
            findings(&outcome.diagnostics),
            [(DiagnosticKind::NoDefaultValue, "/L")]
        );
    }
}
