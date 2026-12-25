//! Seeded synthetic graph generators (design D7).
//!
//! A graph is built from a base shape (R-MAT, path, grid) with dense ids
//! `0..n`, then modifiers (planted hubs, isolates, self-loops and parallel
//! edges), then an id layout. Generators are single-threaded, so output
//! depends only on parameters and seed. Every step appends to `identity`,
//! which results record as the dataset identity.

pub mod rng;
pub mod shape;

use std::sync::Arc;

use arrow_array::{Int64Array, RecordBatch};
use arrow_schema::{DataType, Field, Schema};

use crate::error::{Error, Result};

/// A generated directed multigraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    pub vertices: Vec<i64>,
    pub src: Vec<i64>,
    pub dst: Vec<i64>,
    /// Edge timestamp in milliseconds, for time-ordered workloads.
    pub ts: Vec<i64>,
    /// Vertices planted as hubs, in the current id layout.
    pub hubs: Vec<i64>,
    /// Generator steps, parameters and seeds.
    pub identity: String,
    layout: IdLayout,
}

/// Vertex id layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdLayout {
    /// `0..n`.
    Dense,
    /// A seeded permutation of `0..n`.
    Shuffled,
    /// A seeded bijective 64-bit mix of `0..n`, spread over all of `i64`.
    Sparse,
}

/// Exact numbers of edges injected by [`inject_self_loops_and_parallel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Injected {
    pub self_loops: u64,
    pub parallel_edges: u64,
}

/// Timestamps span about 70 years in milliseconds.
const TS_MASK: u64 = (1 << 41) - 1;

// Stream tags keep each random purpose independent for the same user seed.
const STREAM_RMAT: u64 = 1;
const STREAM_TS: u64 = 2;
const STREAM_HUBS: u64 = 3;
const STREAM_SELF_LOOPS: u64 = 4;
const STREAM_PARALLEL: u64 = 5;
const STREAM_LAYOUT: u64 = 6;

impl Graph {
    fn dense(n: u64, src: Vec<i64>, dst: Vec<i64>, ts_seed: u64, identity: String) -> Self {
        let ts_stream = rng::stream(ts_seed, STREAM_TS);
        let ts = (0..src.len() as u64)
            .map(|e| (rng::at(ts_stream, e) & TS_MASK) as i64)
            .collect();
        Graph {
            vertices: (0..n as i64).collect(),
            src,
            dst,
            ts,
            hubs: Vec::new(),
            identity,
            layout: IdLayout::Dense,
        }
    }

    /// The vertex table: one `Int64` column `id`.
    pub fn vertex_table(&self) -> Result<RecordBatch> {
        let schema = Schema::new(vec![Field::new("id", DataType::Int64, false)]);
        Ok(RecordBatch::try_new(
            Arc::new(schema),
            vec![Arc::new(Int64Array::from(self.vertices.clone()))],
        )?)
    }

    /// The edge table: `src`, `dst`, `edge_id` (the edge's position) and
    /// `ts`, all `Int64`, the same shape as the LDBC edge tables.
    pub fn edge_table(&self) -> Result<RecordBatch> {
        let schema = Schema::new(vec![
            Field::new("src", DataType::Int64, false),
            Field::new("dst", DataType::Int64, false),
            Field::new("edge_id", DataType::Int64, false),
            Field::new("ts", DataType::Int64, false),
        ]);
        let edge_id: Vec<i64> = (0..self.src.len() as i64).collect();
        Ok(RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from(self.src.clone())),
                Arc::new(Int64Array::from(self.dst.clone())),
                Arc::new(Int64Array::from(edge_id)),
                Arc::new(Int64Array::from(self.ts.clone())),
            ],
        )?)
    }

    fn require_dense(&self, step: &str) -> Result<()> {
        if self.layout == IdLayout::Dense {
            Ok(())
        } else {
            Err(Error::Usage(format!(
                "{step} must run before the id layout is applied"
            )))
        }
    }

    fn push_edge(&mut self, src: i64, dst: i64, ts: i64) {
        self.src.push(src);
        self.dst.push(dst);
        self.ts.push(ts);
    }
}

/// R-MAT (Chakrabarti, Zhan and Faloutsos, 2004) with the Graph500 quadrant
/// probabilities a = 0.57, b = 0.19, c = 0.19: `2^scale` vertices and
/// `2^scale * edge_factor` edges with power-law degrees.
pub fn rmat(scale: u32, edge_factor: u64, seed: u64) -> Result<Graph> {
    if !(1..=32).contains(&scale) || edge_factor == 0 {
        return Err(Error::Usage(
            "R-MAT needs 1 <= scale <= 32 and edge_factor >= 1".into(),
        ));
    }
    const A: f64 = 0.57;
    const B: f64 = 0.19;
    const C: f64 = 0.19;
    let n = 1u64 << scale;
    let m = n * edge_factor;
    let stream = rng::stream(seed, STREAM_RMAT);
    let mut src = Vec::with_capacity(m as usize);
    let mut dst = Vec::with_capacity(m as usize);
    for e in 0..m {
        let (mut s, mut d) = (0u64, 0u64);
        for level in 0..u64::from(scale) {
            let r = rng::unit(rng::at(stream, e * u64::from(scale) + level));
            let (sb, db) = if r < A {
                (0, 0)
            } else if r < A + B {
                (0, 1)
            } else if r < A + B + C {
                (1, 0)
            } else {
                (1, 1)
            };
            s = (s << 1) | sb;
            d = (d << 1) | db;
        }
        src.push(s as i64);
        dst.push(d as i64);
    }
    Ok(Graph::dense(
        n,
        src,
        dst,
        seed,
        format!("rmat(scale={scale},edge_factor={edge_factor},seed={seed})"),
    ))
}

/// A directed path `0 -> 1 -> ... -> n-1`; undirected diameter `n - 1`.
pub fn path(n: u64) -> Result<Graph> {
    if n == 0 {
        return Err(Error::Usage("a path needs at least one vertex".into()));
    }
    let src = (0..n as i64 - 1).collect();
    let dst = (1..n as i64).collect();
    Ok(Graph::dense(n, src, dst, 0, format!("path(n={n})")))
}

/// A `width x height` grid with edges to the right and downward neighbour;
/// undirected diameter `(width - 1) + (height - 1)`.
pub fn grid(width: u64, height: u64) -> Result<Graph> {
    if width == 0 || height == 0 {
        return Err(Error::Usage("a grid needs width and height >= 1".into()));
    }
    let id = |x: u64, y: u64| (y * width + x) as i64;
    let (mut src, mut dst) = (Vec::new(), Vec::new());
    for y in 0..height {
        for x in 0..width {
            if x + 1 < width {
                src.push(id(x, y));
                dst.push(id(x + 1, y));
            }
            if y + 1 < height {
                src.push(id(x, y));
                dst.push(id(x, y + 1));
            }
        }
    }
    Ok(Graph::dense(
        width * height,
        src,
        dst,
        0,
        format!("grid(width={width},height={height})"),
    ))
}

/// Plants `count` hubs: hub `h` is vertex `h`, given out-edges to
/// `ceil(fraction * n)` distinct other vertices chosen by seed. Each hub's
/// out-degree is therefore at least that number, independent of the base
/// graph's noise.
pub fn plant_hubs(mut graph: Graph, count: u64, fraction: f64, seed: u64) -> Result<Graph> {
    graph.require_dense("plant_hubs")?;
    let n = graph.vertices.len() as u64;
    let targets = (fraction * n as f64).ceil() as u64;
    if count > n || !(0.0..=1.0).contains(&fraction) || targets + 1 > n.max(1) {
        return Err(Error::Usage(format!(
            "cannot plant {count} hubs reaching {fraction} of {n} vertices"
        )));
    }
    let stream = rng::stream(seed, STREAM_HUBS);
    let mut draw = 0u64;
    for hub in 0..count {
        // Partial Fisher-Yates over the other vertices picks distinct targets.
        let mut others: Vec<u64> = (0..n).filter(|&v| v != hub).collect();
        for i in 0..targets as usize {
            let j = i + rng::below(rng::at(stream, draw), (others.len() - i) as u64) as usize;
            draw += 1;
            others.swap(i, j);
            let ts = (rng::at(stream, draw) & TS_MASK) as i64;
            draw += 1;
            graph.push_edge(hub as i64, others[i] as i64, ts);
        }
        graph.hubs.push(hub as i64);
    }
    graph.identity += &format!("+hubs(count={count},fraction={fraction},seed={seed})");
    Ok(graph)
}

/// Adds `round(fraction * n)` new vertices with no edges. Returns the graph
/// and the exact number added.
pub fn add_isolates(mut graph: Graph, fraction: f64) -> Result<(Graph, u64)> {
    graph.require_dense("add_isolates")?;
    if !(fraction >= 0.0 && fraction.is_finite()) {
        return Err(Error::Usage(
            "isolate fraction must be a finite non-negative number".into(),
        ));
    }
    let n = graph.vertices.len() as i64;
    let added = (fraction * n as f64).round() as i64;
    graph.vertices.extend(n..n + added);
    graph.identity += &format!("+isolates(fraction={fraction})");
    Ok((graph, added as u64))
}

/// For each existing edge, adds with probability `self_loop_rate` a
/// self-loop on its source, and with probability `parallel_rate` a copy of
/// the edge. Returns the exact numbers injected.
pub fn inject_self_loops_and_parallel(
    mut graph: Graph,
    self_loop_rate: f64,
    parallel_rate: f64,
    seed: u64,
) -> Result<(Graph, Injected)> {
    if !(0.0..=1.0).contains(&self_loop_rate) || !(0.0..=1.0).contains(&parallel_rate) {
        return Err(Error::Usage("injection rates must be in [0, 1]".into()));
    }
    let loops = rng::stream(seed, STREAM_SELF_LOOPS);
    let parallel = rng::stream(seed, STREAM_PARALLEL);
    let mut injected = Injected {
        self_loops: 0,
        parallel_edges: 0,
    };
    for e in 0..graph.src.len() {
        let (s, d, ts) = (graph.src[e], graph.dst[e], graph.ts[e]);
        if rng::unit(rng::at(loops, e as u64)) < self_loop_rate {
            graph.push_edge(s, s, ts);
            injected.self_loops += 1;
        }
        if rng::unit(rng::at(parallel, e as u64)) < parallel_rate {
            graph.push_edge(s, d, ts);
            injected.parallel_edges += 1;
        }
    }
    graph.identity += &format!(
        "+inject(self_loop_rate={self_loop_rate},parallel_rate={parallel_rate},seed={seed})"
    );
    Ok((graph, injected))
}

/// Re-labels every vertex id with `layout`. The mapping is a bijection, so
/// the graph's shape is unchanged.
pub fn apply_layout(mut graph: Graph, layout: IdLayout, seed: u64) -> Result<Graph> {
    graph.require_dense("apply_layout")?;
    let n = graph.vertices.len() as u64;
    let map: Box<dyn Fn(i64) -> i64> = match layout {
        IdLayout::Dense => Box::new(|v| v),
        IdLayout::Shuffled => {
            let permutation = shuffled_ids(n, seed);
            Box::new(move |v| permutation[v as usize])
        }
        IdLayout::Sparse => {
            let key = rng::stream(seed, STREAM_LAYOUT);
            Box::new(move |v| sparse_id(v as u64, key))
        }
    };
    for v in graph
        .vertices
        .iter_mut()
        .chain(&mut graph.src)
        .chain(&mut graph.dst)
        .chain(&mut graph.hubs)
    {
        *v = map(*v);
    }
    graph.identity += &format!("+layout({layout:?},seed={seed})");
    graph.layout = layout;
    Ok(graph)
}

/// A seeded permutation of `0..n` (Fisher-Yates).
pub fn shuffled_ids(n: u64, seed: u64) -> Vec<i64> {
    let stream = rng::stream(seed, STREAM_LAYOUT);
    let mut ids: Vec<i64> = (0..n as i64).collect();
    for i in (1..ids.len()).rev() {
        let j = rng::below(rng::at(stream, i as u64), i as u64 + 1) as usize;
        ids.swap(i, j);
    }
    ids
}

/// Bijective on `u64`: XOR with a key, then the SplitMix64 mix.
pub fn sparse_id(v: u64, key: u64) -> i64 {
    rng::mix64(v ^ key) as i64
}
