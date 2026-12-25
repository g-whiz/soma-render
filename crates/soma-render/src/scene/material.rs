use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::Arc;

use crate::math::{Rgb, Vec2, Vec3, Vec4};
use crate::{Error, ErrorKind, Result};

/// A named material, which says how a surface scatters light.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Material {
    /// The name, which is for people and need not be unique.
    pub name: Arc<str>,
    /// The nodes that compute the material.
    pub graph: MaterialGraph,
}

/// The nodes of a [`Material`] and the connections between them.
///
/// Every connection leads to a node of the graph, the node names are unique, no
/// node depends on itself, and every number is finite. The graph does not know
/// which definitions exist or which inputs they have, so a material with an
/// unknown definition is valid here.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialGraph {
    nodes: Vec<Node>,
    surface: OutputRef,
}

/// One computation in a [`MaterialGraph`].
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Node {
    /// The name, which is unique in the graph.
    pub name: Arc<str>,
    /// The name of the `MaterialX` node definition that says what the node
    /// computes, such as `ND_open_pbr_surface_surfaceshader`.
    ///
    /// `MaterialX` is an open standard for describing materials.
    pub definition: Arc<str>,
    /// The inputs that the graph sets, by name.
    pub inputs: BTreeMap<Arc<str>, Input>,
}

/// The source of one input of a [`Node`].
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "an input either has a value of its own or takes one from another node"
)]
pub enum Input {
    /// A value that does not change over the surface.
    Value(Value),
    /// The output of another node.
    Connection(OutputRef),
}

/// A reference to one output of a [`Node`] in the same [`MaterialGraph`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct OutputRef {
    /// The index of the node in [`MaterialGraph::nodes`].
    pub node: usize,
    /// The name of the output.
    pub output: Arc<str>,
}

/// A value of an input of a [`Node`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// A truth value.
    Bool(bool),
    /// An integer.
    Int(i32),
    /// A number.
    Float(f32),
    /// A vector with two components.
    Vec2(Vec2),
    /// A vector with three components.
    Vec3(Vec3),
    /// A vector with four components.
    Vec4(Vec4),
    /// A linear colour.
    Color(Rgb),
    /// A text, such as the name of a mode.
    Text(Arc<str>),
    /// An image.
    Image(Image),
}

/// An image file in memory, still encoded.
///
/// The bytes are those of the file, such as a PNG or a JPEG file, and
/// nothing has checked that they can be decoded. Items that use one file can
/// share its bytes by cloning the image.
#[derive(Clone, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Image {
    /// A label for messages, such as the path of the file. It has no other
    /// meaning and need not be unique.
    pub name: Arc<str>,
    /// The content of the file.
    pub bytes: Arc<[u8]>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { name, bytes } = self;
        f.debug_struct("Image")
            .field("name", name)
            .field("byte_count", &bytes.len())
            .finish()
    }
}

impl MaterialGraph {
    /// Creates a graph from its nodes and the output that describes the
    /// surface.
    ///
    /// Use this to build a [`Material`]. The order of the nodes has no meaning
    /// except that each [`OutputRef`] names a node by its index.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeMap;
    ///
    /// use soma_render::scene::{Input, MaterialGraph, Node, OutputRef, Value};
    ///
    /// let surface = Node {
    ///     name: "surface".into(),
    ///     definition: "ND_open_pbr_surface_surfaceshader".into(),
    ///     inputs: BTreeMap::from([(
    ///         "specular_roughness".into(),
    ///         Input::Value(Value::Float(0.3)),
    ///     )]),
    /// };
    /// let output = OutputRef { node: 0, output: "out".into() };
    /// let graph = MaterialGraph::new(vec![surface], output)?;
    /// assert_eq!(graph.nodes().len(), 1);
    /// # Ok::<(), soma_render::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidGraph`] in these cases:
    ///
    /// - `surface` or a connection names a node that does not exist.
    /// - Two nodes have the same name.
    /// - The connections form a cycle.
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number is not finite.
    pub fn new(nodes: Vec<Node>, surface: OutputRef) -> Result<Self> {
        check_nodes(&nodes)?;
        check_connections(&nodes, &surface)?;
        Ok(Self { nodes, surface })
    }

    /// Returns the nodes, in the order in which [`MaterialGraph::new`] got
    /// them.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Returns the output that describes the surface.
    #[must_use]
    pub fn surface(&self) -> &OutputRef {
        &self.surface
    }
}

impl Node {
    fn connections(&self) -> impl Iterator<Item = &OutputRef> {
        self.inputs.values().filter_map(|input| match input {
            Input::Connection(source) => Some(source),
            Input::Value(_) => None,
        })
    }
}

impl Value {
    fn is_finite(&self) -> bool {
        match self {
            Self::Bool(_) | Self::Int(_) | Self::Text(_) | Self::Image(_) => true,
            Self::Float(value) => value.is_finite(),
            Self::Vec2(value) => value.is_finite(),
            Self::Vec3(value) => value.is_finite(),
            Self::Vec4(value) => value.is_finite(),
            Self::Color(value) => value.is_finite(),
        }
    }
}

fn graph_error(kind: ErrorKind, problem: impl Into<String>) -> Error {
    Error::new(kind, "create material graph", problem)
}

fn check_nodes(nodes: &[Node]) -> Result<()> {
    let mut names = HashSet::with_capacity(nodes.len());
    for node in nodes {
        if !names.insert(&node.name) {
            let problem = format!("two nodes have the name {:?}", node.name);
            return Err(graph_error(ErrorKind::InvalidGraph, problem));
        }
        for (name, input) in &node.inputs {
            if matches!(input, Input::Value(value) if !value.is_finite()) {
                let problem = format!("input {name:?} of node {:?} is not finite", node.name);
                return Err(graph_error(ErrorKind::InvalidValue, problem));
            }
        }
    }
    Ok(())
}

fn check_connections(nodes: &[Node], surface: &OutputRef) -> Result<()> {
    let connections = || nodes.iter().flat_map(Node::connections);
    if let Some(missing) = connections()
        .chain([surface])
        .find(|source| source.node >= nodes.len())
    {
        let problem = format!("no node has the index {}", missing.node);
        return Err(graph_error(ErrorKind::InvalidGraph, problem));
    }

    let mut waiting_consumers = vec![0_usize; nodes.len()];
    for source in connections() {
        waiting_consumers[source.node] += 1;
    }
    let mut ready: Vec<usize> = (0..nodes.len())
        .filter(|&node| waiting_consumers[node] == 0)
        .collect();
    let mut visited = 0;
    while let Some(node) = ready.pop() {
        visited += 1;
        for source in nodes[node].connections() {
            waiting_consumers[source.node] -= 1;
            if waiting_consumers[source.node] == 0 {
                ready.push(source.node);
            }
        }
    }
    if visited < nodes.len() {
        let problem = "the connections form a cycle";
        return Err(graph_error(ErrorKind::InvalidGraph, problem));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Image, Input, MaterialGraph, Node, OutputRef, Value};
    use crate::ErrorKind;
    use crate::math::{Rgb, Vec2, Vec3, Vec4};

    fn output(node: usize) -> OutputRef {
        OutputRef {
            node,
            output: "out".into(),
        }
    }

    fn node(name: &str, sources: &[usize]) -> Node {
        Node {
            name: name.into(),
            definition: "ND_open_pbr_surface_surfaceshader".into(),
            inputs: sources
                .iter()
                .enumerate()
                .map(|(index, &source)| {
                    let name: Arc<str> = format!("in{index}").into();
                    (name, Input::Connection(output(source)))
                })
                .collect(),
        }
    }

    fn kind(nodes: Vec<Node>, surface: usize) -> Option<ErrorKind> {
        MaterialGraph::new(nodes, output(surface))
            .err()
            .map(|error| error.kind())
    }

    #[test]
    fn new_accepts_shared_and_unused_nodes() {
        let nodes = vec![
            node("surface", &[1, 2, 1]),
            node("left", &[3]),
            node("right", &[3]),
            node("shared", &[]),
            node("unused", &[0]),
        ];
        assert_eq!(kind(nodes, 0), None);
    }

    #[test]
    fn new_rejects_missing_nodes() {
        let expected = Some(ErrorKind::InvalidGraph);
        assert_eq!(kind(vec![], 0), expected);
        assert_eq!(kind(vec![node("a", &[])], 1), expected);
        assert_eq!(kind(vec![node("a", &[1])], 0), expected);
    }

    #[test]
    fn new_rejects_duplicate_names() {
        let nodes = vec![node("a", &[]), node("a", &[])];
        assert_eq!(kind(nodes, 0), Some(ErrorKind::InvalidGraph));
    }

    #[test]
    fn new_rejects_cycles() {
        let expected = Some(ErrorKind::InvalidGraph);
        assert_eq!(kind(vec![node("a", &[0])], 0), expected);
        let unreachable_cycle = vec![node("a", &[]), node("b", &[2]), node("c", &[1])];
        assert_eq!(kind(unreachable_cycle, 0), expected);
    }

    #[test]
    fn new_accepts_a_long_chain() {
        let length = 100_000;
        let mut nodes: Vec<Node> = (1..length)
            .map(|next| node(&next.to_string(), &[next]))
            .collect();
        nodes.push(node("last", &[]));
        assert_eq!(kind(nodes, 0), None);
    }

    #[test]
    fn new_accepts_a_value_of_every_type() {
        let image = Image {
            name: "wood.png".into(),
            bytes: vec![0; 3].into(),
        };
        for value in [
            Value::Bool(true),
            Value::Int(-1),
            Value::Float(0.5),
            Value::Vec2(Vec2::default()),
            Value::Vec3(Vec3::default()),
            Value::Vec4(Vec4::default()),
            Value::Color(Rgb::default()),
            Value::Text("mode".into()),
            Value::Image(image),
        ] {
            let mut surface = node("surface", &[]);
            surface.inputs.insert("in".into(), Input::Value(value));
            let graph = MaterialGraph::new(vec![surface.clone()], output(0)).unwrap();
            assert_eq!(graph.nodes(), [surface]);
        }
    }

    #[test]
    fn new_rejects_non_finite_values() {
        let nan = f32::NAN;
        for value in [
            Value::Float(nan),
            Value::Vec2(Vec2 { x: 0.0, y: nan }),
            Value::Vec3(Vec3 {
                z: nan,
                ..Vec3::default()
            }),
            Value::Vec4(Vec4 {
                w: nan,
                ..Vec4::default()
            }),
            Value::Color(Rgb {
                b: nan,
                ..Rgb::default()
            }),
        ] {
            let mut surface = node("surface", &[]);
            surface.inputs.insert("in".into(), Input::Value(value));
            assert_eq!(kind(vec![surface], 0), Some(ErrorKind::InvalidValue));
        }
    }

    #[test]
    fn image_debug_output_omits_the_bytes() {
        let image = Image {
            name: "sky.exr".into(),
            bytes: vec![0; 3].into(),
        };
        assert_eq!(
            format!("{image:?}"),
            "Image { name: \"sky.exr\", byte_count: 3 }"
        );
    }
}
