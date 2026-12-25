//! Section 4: generators checked against the independent shape report and
//! closed-form values. Generators are single-threaded and have no parallel
//! threshold, so any test size exercises the only code path.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use std::collections::HashSet;

use spike_harness::generate::shape::{ShapeReport, shape_report};
use spike_harness::generate::{
    Graph, IdLayout, add_isolates, apply_layout, grid, inject_self_loops_and_parallel, path,
    plant_hubs, rmat, rng, shuffled_ids, sparse_id,
};

fn report(g: &Graph, with_diameter: bool) -> ShapeReport {
    shape_report(
        &g.vertex_table().unwrap(),
        &g.edge_table().unwrap(),
        with_diameter,
    )
    .unwrap()
}

// Task 4.1

#[test]
fn splitmix64_matches_the_published_reference_for_seed_zero() {
    // Outputs of Vigna's splitmix64.c with x = 0.
    let expected = [
        0xE220_A839_7B1D_CDAF,
        0x6E78_9E6A_A1B9_65F4,
        0x06C4_5D18_8009_454F,
        0xF88B_B8A8_724C_81EC,
        0x1B39_896A_51A8_749B,
    ];
    let actual: Vec<u64> = (0..5).map(|i| rng::at(0, i)).collect();
    assert_eq!(actual, expected);
}

#[test]
fn shuffled_ids_are_a_permutation_of_0_to_n() {
    let ids = shuffled_ids(10_000, 7);
    let set: HashSet<i64> = ids.iter().copied().collect();
    assert_eq!(set, (0..10_000).collect());
    assert_ne!(
        ids,
        (0..10_000).collect::<Vec<_>>(),
        "a shuffle should move ids"
    );
}

#[test]
fn sparse_ids_are_injective_on_0_to_n() {
    let set: HashSet<i64> = (0..10_000u64).map(|v| sparse_id(v, 0x1234)).collect();
    assert_eq!(set.len(), 10_000);
}

#[test]
fn layouts_relabel_without_changing_shape() {
    let base = path(100).unwrap();
    let dense = report(&base, true);
    for layout in [IdLayout::Dense, IdLayout::Shuffled, IdLayout::Sparse] {
        let relabelled = apply_layout(base.clone(), layout, 3).unwrap();
        let r = report(&relabelled, true);
        assert_eq!(
            (r.vertices, r.edges, r.diameter, r.max_out_degree),
            (
                dense.vertices,
                dense.edges,
                dense.diameter,
                dense.max_out_degree
            )
        );
    }
    let laid_out = apply_layout(base, IdLayout::Sparse, 3).unwrap();
    assert!(
        add_isolates(laid_out, 0.1).is_err(),
        "modifiers need dense ids"
    );
}

// Task 4.2

fn five_edge_graph(vertices: Vec<i64>, edges: &[(i64, i64)]) -> ShapeReport {
    use std::sync::Arc;

    use arrow_array::{Int64Array, RecordBatch};
    use arrow_schema::{DataType, Field, Schema};
    let v = RecordBatch::try_new(
        Arc::new(Schema::new(vec![Field::new("id", DataType::Int64, false)])),
        vec![Arc::new(Int64Array::from(vertices))],
    )
    .unwrap();
    let e = RecordBatch::try_new(
        Arc::new(Schema::new(vec![
            Field::new("src", DataType::Int64, false),
            Field::new("dst", DataType::Int64, false),
        ])),
        vec![
            Arc::new(Int64Array::from(
                edges.iter().map(|e| e.0).collect::<Vec<_>>(),
            )),
            Arc::new(Int64Array::from(
                edges.iter().map(|e| e.1).collect::<Vec<_>>(),
            )),
        ],
    )
    .unwrap();
    shape_report(&v, &e, true).unwrap()
}

#[test]
fn shape_report_counts_a_hand_written_graph() {
    // 1->2, 2->3, 2->3 (parallel), 3->3 (self-loop), 4->2; vertex 9 isolated.
    let r = five_edge_graph(
        vec![1, 2, 3, 4, 9],
        &[(1, 2), (2, 3), (2, 3), (3, 3), (4, 2)],
    );
    assert_eq!(r.vertices, 5);
    assert_eq!(r.edges, 5);
    assert_eq!(r.self_loops, 1);
    assert_eq!(r.parallel_edges, 1);
    assert_eq!(r.isolates, 1);
    assert_eq!(r.max_out_degree, 2); // vertex 2
    assert_eq!(r.max_in_degree, 3); // vertex 3: 2->3 twice and 3->3
    assert_eq!(r.top_out_degrees[0], (2, 2));
    assert_eq!(r.diameter, None, "vertex 9 disconnects the graph");
}

#[test]
fn shape_report_diameter_of_a_connected_hand_written_graph() {
    // A star 0-1, 0-2, 0-3 plus a tail 3->4, 4->5: longest shortest path 1..5 = 4.
    let r = five_edge_graph(
        vec![0, 1, 2, 3, 4, 5],
        &[(0, 1), (0, 2), (0, 3), (3, 4), (4, 5)],
    );
    assert_eq!(r.diameter, Some(4));
    assert_eq!((r.self_loops, r.parallel_edges, r.isolates), (0, 0, 0));
}

// Task 4.3

#[test]
fn rmat_is_deterministic_per_seed_and_has_the_requested_size() {
    let a = rmat(10, 16, 42).unwrap();
    let b = rmat(10, 16, 42).unwrap();
    let c = rmat(10, 16, 43).unwrap();
    assert_eq!(a.edge_table().unwrap(), b.edge_table().unwrap());
    assert_ne!(a.edge_table().unwrap(), c.edge_table().unwrap());
    let r = report(&a, false);
    assert_eq!(r.edges, (1 << 10) * 16);
    assert_eq!(r.vertices, 1 << 10);
    // Power-law skew: the busiest vertex has far more than the mean degree of 16.
    assert!(r.max_out_degree > 160, "{r:?}");
}

#[test]
fn planted_hubs_reach_their_requested_fraction() {
    let base = rmat(12, 4, 1).unwrap();
    let n = base.vertices.len() as f64;
    let g = plant_hubs(base, 3, 0.25, 9).unwrap();
    let g = apply_layout(g, IdLayout::Shuffled, 5).unwrap();
    let r = report(&g, false);
    for hub in &g.hubs {
        let degree = r
            .top_out_degrees
            .iter()
            .find(|(id, _)| id == hub)
            .map(|d| d.1)
            .unwrap_or(0);
        assert!(
            degree as f64 >= 0.25 * n,
            "hub {hub} has degree {degree}: {r:?}"
        );
    }
    assert_eq!(g.hubs.len(), 3);
}

// Task 4.4

#[test]
fn path_diameter_is_n_minus_one() {
    let r = report(&path(1000).unwrap(), true);
    assert_eq!(r.diameter, Some(999));
    assert_eq!((r.vertices, r.edges), (1000, 999));
}

#[test]
fn grid_diameter_is_width_plus_height_minus_two() {
    let r = report(&grid(40, 25).unwrap(), true);
    assert_eq!(r.diameter, Some(39 + 24));
    assert_eq!(r.edges, 39 * 25 + 40 * 24);
}

// Task 4.5

#[test]
fn isolates_are_counted_exactly() {
    let (g, added) = add_isolates(path(1000).unwrap(), 0.1).unwrap();
    assert_eq!(added, 100);
    let r = report(&g, false);
    assert_eq!(r.isolates, 100);
    assert_eq!(r.vertices, 1100);
}

#[test]
fn injected_self_loops_and_parallel_edges_are_counted_exactly() {
    let base = path(5000).unwrap();
    let before = report(&base, false);
    assert_eq!((before.self_loops, before.parallel_edges), (0, 0));

    let (g, injected) = inject_self_loops_and_parallel(base, 0.05, 0.03, 11).unwrap();
    assert!(injected.self_loops > 0 && injected.parallel_edges > 0);
    let r = report(&g, false);
    assert_eq!(r.self_loops, injected.self_loops);
    assert_eq!(r.parallel_edges, injected.parallel_edges);
    assert_eq!(
        r.edges,
        4999 + injected.self_loops + injected.parallel_edges
    );
}
