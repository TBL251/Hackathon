use crate::geom::{polygon_area, round_vec2_10, RigidTransform, Vec2};

pub const DEFAULT_CUT_GAP_MM: f64 = 1.0;
pub const CHECKER_EPSILON_MM: f64 = 1e-6;

/// Extensible rotation policy so Finals rules (e.g. grainline / fixed angles) drop in cleanly.
#[derive(Clone, Debug, PartialEq)]
pub enum RotationPolicy {
    Continuous,
    AllowedAnglesRad(Vec<f64>),
}

/// Extensible optimization objective for Qualifiers (`MaxCompleteSets`) and Finals twists.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum ObjectiveMode {
    #[default]
    MaxCompleteSets,
    /// Minimize `used_max_x` for an exact `fixed_n` number of complete sets.
    MinStripLength { fixed_n: usize },
    /// Multi-bundle / weighted set value objective (`sum(weight_k)`).
    MaxWeightedBundles { set_weights: Vec<f64> },
}

/// Extensible problem constraints (Qualifiers defaults + Finals extension points).
#[derive(Clone, Debug, PartialEq)]
pub struct Constraints {
    pub gap: f64,
    pub epsilon: f64,
    pub allow_flip: bool,
    pub rotation: RotationPolicy,
    /// Optional per-piece rotation override indexed by `spec_idx` (`None` inherits `self.rotation`).
    pub piece_rotations: Vec<Option<RotationPolicy>>,
    pub defect_zones: Vec<Vec<Vec2>>,
    pub objective: ObjectiveMode,
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            gap: DEFAULT_CUT_GAP_MM,
            epsilon: CHECKER_EPSILON_MM,
            allow_flip: false,
            rotation: RotationPolicy::Continuous,
            piece_rotations: Vec::new(),
            defect_zones: Vec::new(),
            objective: ObjectiveMode::MaxCompleteSets,
        }
    }
}

impl Constraints {
    #[inline]
    pub fn effective_rotation_for(&self, spec_idx: usize) -> &RotationPolicy {
        self.piece_rotations
            .get(spec_idx)
            .and_then(|opt| opt.as_ref())
            .unwrap_or(&self.rotation)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Polygon { vertices: Vec<Vec2> },
    Circle { radius: f64 },
}

impl Shape {
    pub fn area(&self) -> f64 {
        match self {
            Shape::Polygon { vertices } => polygon_area(vertices),
            Shape::Circle { radius } => std::f64::consts::PI * radius * radius,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PieceSpec {
    pub id: String,
    pub quantity: usize,
    pub shape: Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub length: f64,
    pub width: f64,
    pub pieces: Vec<PieceSpec>,
    pub constraints: Constraints,
}

impl Problem {
    pub fn pieces_per_set(&self) -> usize {
        self.pieces.iter().map(|p| p.quantity).sum()
    }

    pub fn set_area(&self) -> f64 {
        self.pieces
            .iter()
            .map(|p| p.shape.area() * (p.quantity as f64))
            .sum()
    }

    pub fn sheet_area(&self) -> f64 {
        self.length * self.width
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlacedShape {
    Polygon { vertices: Vec<Vec2> },
    Circle { center: Vec2 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub set_id: usize,
    pub piece_id: String,
    pub shape: PlacedShape,
}

impl Placement {
    /// Builds a placement by rigidly transforming original vertices (keeping exact count & order)
    /// and rounding coordinates to 10 decimal places to match serialized output bit-for-bit.
    pub fn from_transform_rounded(set_id: usize, spec: &PieceSpec, tf: RigidTransform) -> Self {
        let shape = match &spec.shape {
            Shape::Polygon { vertices } => {
                let transformed = vertices
                    .iter()
                    .map(|&v| round_vec2_10(tf.apply(v)))
                    .collect();
                PlacedShape::Polygon {
                    vertices: transformed,
                }
            }
            Shape::Circle { .. } => PlacedShape::Circle {
                center: round_vec2_10(tf.apply(Vec2::ZERO)),
            },
        };
        Self {
            set_id,
            piece_id: spec.id.clone(),
            shape,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Solution {
    pub placements: Vec<Placement>,
}

impl Solution {
    pub fn empty() -> Self {
        Self {
            placements: Vec::new(),
        }
    }
}
