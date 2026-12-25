//! Independent shape report over generated Arrow tables (design D7).
//!
//! A plain counting pass over the emitted tables, written separately from
//! the generators, so tests compare closed-form expectations against a
//! report the generator did not compute.

use std::collections::{HashMap, HashSet, VecDeque};

use arrow_array::{Array, Int64Array, RecordBatch};

use crate::error::{Error, Result};

/// Counts and extremes of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeReport {
    pub vertices: u64,
    pub edges: u64,
    pub self_loops: u64,
    /// Edges whose ordered `(src, dst)` pair already occurred earlier.
    pub parallel_edges: u64,
    /// Vertices with no incident edge.
    pub isolates: u64,
    pub max_out_degree: u64,
    pub max_in_degree: u64,
    /// Up to 16 vertices with the highest out-degree, highest first, ties by id.
    pub top_out_degrees: Vec<(i64, u64)>,
    /// Undirected diameter by BFS from every vertex; `None` when not
    /// requested, empty, or disconnected.
    pub diameter: Option<u64>,
}

/// Computes the report from a vertex table (`id`) and an edge table (`src`,
/// `dst`). The diameter costs one BFS per vertex, so it is opt-in.
pub fn shape_report(
    vertices: &RecordBatch,
    edges: &RecordBatch,
    with_diameter: bool,
) -> Result<ShapeReport> {
    let ids = int64_column(vertices, "id")?;
    let src = int64_column(edges, "src")?;
    let dst = int64_column(edges, "dst")?;
    let n = ids.len();
    let mut index = HashMap::with_capacity(n);
    for (i, id) in ids.values().iter().enumerate() {
        if index.insert(*id, i).is_some() {
            return Err(Error::Usage(format!("duplicate vertex id {id}")));
        }
    }
    let lookup = |id: i64| {
        index
            .get(&id)
            .copied()
            .ok_or_else(|| Error::Usage(format!("edge endpoint {id} is not a vertex")))
    };

    let mut out_degree = vec![0u64; n];
    let mut in_degree = vec![0u64; n];
    let mut seen = HashSet::with_capacity(src.len());
    let (mut self_loops, mut parallel_edges) = (0, 0);
    let mut neighbours: Vec<Vec<usize>> = if with_diameter {
        vec![Vec::new(); n]
    } else {
        Vec::new()
    };
    for (&s, &d) in src.values().iter().zip(dst.values().iter()) {
        let (si, di) = (lookup(s)?, lookup(d)?);
        out_degree[si] += 1;
        in_degree[di] += 1;
        self_loops += u64::from(s == d);
        parallel_edges += u64::from(!seen.insert((s, d)));
        if with_diameter {
            neighbours[si].push(di);
            neighbours[di].push(si);
        }
    }

    let mut top: Vec<(i64, u64)> = ids
        .values()
        .iter()
        .zip(&out_degree)
        .map(|(&id, &deg)| (id, deg))
        .collect();
    top.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    top.truncate(16);

    Ok(ShapeReport {
        vertices: n as u64,
        edges: src.len() as u64,
        self_loops,
        parallel_edges,
        isolates: (0..n)
            .filter(|&i| out_degree[i] + in_degree[i] == 0)
            .count() as u64,
        max_out_degree: out_degree.iter().copied().max().unwrap_or(0),
        max_in_degree: in_degree.iter().copied().max().unwrap_or(0),
        top_out_degrees: top,
        diameter: if with_diameter {
            diameter(&neighbours)
        } else {
            None
        },
    })
}

/// Largest BFS eccentricity over all vertices; `None` if empty or
/// disconnected.
fn diameter(neighbours: &[Vec<usize>]) -> Option<u64> {
    let mut best = 0;
    let mut distance = vec![u64::MAX; neighbours.len()];
    for start in 0..neighbours.len() {
        distance.fill(u64::MAX);
        distance[start] = 0;
        let mut queue = VecDeque::from([start]);
        let mut reached = 1;
        while let Some(v) = queue.pop_front() {
            for &w in &neighbours[v] {
                if distance[w] == u64::MAX {
                    distance[w] = distance[v] + 1;
                    best = best.max(distance[w]);
                    reached += 1;
                    queue.push_back(w);
                }
            }
        }
        if reached != neighbours.len() {
            return None;
        }
    }
    (!neighbours.is_empty()).then_some(best)
}

fn int64_column<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a Int64Array> {
    let column = batch
        .column_by_name(name)
        .ok_or_else(|| Error::Usage(format!("missing column {name}")))?;
    if column.null_count() > 0 {
        return Err(Error::Usage(format!("column {name} has nulls")));
    }
    column
        .as_any()
        .downcast_ref::<Int64Array>()
        .ok_or_else(|| Error::Usage(format!("column {name} is not Int64")))
}
