//! Tasks 5.2 and 5.3: the hand-written fixture and the typed loader.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use std::path::{Path, PathBuf};

use arrow_array::{
    Array, Date32Array, Int32Array, Int64Array, ListArray, RecordBatch, StringArray,
    TimestampMillisecondArray,
};
use arrow_schema::{DataType, TimeUnit};
use spike_harness::ldbc::fetch::collect_part_files;
use spike_harness::ldbc::load::{LdbcGraph, load_snapshot};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ldbc-mini/initial_snapshot")
}

fn load() -> LdbcGraph {
    load_snapshot(&fixture()).unwrap()
}

fn column<'a, T: 'static>(batch: &'a RecordBatch, name: &str) -> &'a T {
    batch
        .column_by_name(name)
        .unwrap_or_else(|| panic!("no column {name}"))
        .as_any()
        .downcast_ref::<T>()
        .unwrap()
}

#[test]
fn fixture_is_small_and_hand_written() {
    let mut parts = Vec::new();
    collect_part_files(&fixture(), &mut parts).unwrap();
    let total: u64 = parts
        .iter()
        .map(|p| std::fs::metadata(p).unwrap().len())
        .sum();
    assert!(total < 10 * 1024, "{total} bytes");
    // Invented values only: documentation IPs and example.org addresses.
    for part in &parts {
        let text = std::fs::read_to_string(part).unwrap();
        for value in text.split(['|', '\n', ';']) {
            if value.contains('@') {
                assert!(value.ends_with("@example.org"), "{value}");
            }
            if value.matches('.').count() == 3
                && value.chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                assert!(value.starts_with("192.0.2."), "{value}");
            }
        }
    }
    let comment_parts = parts
        .iter()
        .filter(|p| p.parent().unwrap().ends_with("Comment"))
        .count();
    assert_eq!(comment_parts, 2);
}

#[test]
fn columns_have_their_declared_types() {
    let g = load();
    let person = &g.vertices["Person"][0];
    let schema = person.schema();
    assert_eq!(
        schema.field_with_name("id").unwrap().data_type(),
        &DataType::Int64
    );
    assert_eq!(
        schema.field_with_name("creationDate").unwrap().data_type(),
        &DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into()))
    );
    assert_eq!(
        schema.field_with_name("birthday").unwrap().data_type(),
        &DataType::Date32
    );
    assert_eq!(
        schema.field_with_name("firstName").unwrap().data_type(),
        &DataType::Utf8
    );
    assert_eq!(
        schema
            .field_with_name("LocationCityId")
            .unwrap()
            .data_type(),
        &DataType::Int64
    );
    assert!(
        matches!(schema.field_with_name("language").unwrap().data_type(), DataType::List(f) if f.data_type() == &DataType::Utf8)
    );
    assert!(matches!(
        schema.field_with_name("email").unwrap().data_type(),
        DataType::List(_)
    ));

    let post = g.vertices["Post"][0].schema();
    assert_eq!(
        post.field_with_name("length").unwrap().data_type(),
        &DataType::Int32
    );
    assert_eq!(
        post.field_with_name("language").unwrap().data_type(),
        &DataType::Utf8,
        "Post.language is not a list"
    );
    let study = g.edges["Person_studyAt_University"][0].schema();
    assert_eq!(
        study.field_with_name("classYear").unwrap().data_type(),
        &DataType::Int32
    );
    let work = g.edges["Person_workAt_Company"][0].schema();
    assert_eq!(
        work.field_with_name("workFrom").unwrap().data_type(),
        &DataType::Int32
    );
}

#[test]
fn timestamps_and_dates_have_the_expected_values() {
    let g = load();
    let person = &g.vertices["Person"][0];
    // 2012-03-04T05:06:07.890+00:00, computed independently.
    assert_eq!(
        column::<TimestampMillisecondArray>(person, "creationDate").value(0),
        1_330_837_567_890
    );
    // 1990-01-02 is day 7306 after the epoch.
    assert_eq!(column::<Date32Array>(person, "birthday").value(0), 7306);
    assert_eq!(
        column::<Int32Array>(&g.vertices["Post"][0], "length").value(0),
        5
    );
}

#[test]
fn list_columns_split_on_semicolons() {
    let g = load();
    let person = &g.vertices["Person"][0];
    let items = |name: &str, row: usize| -> Vec<String> {
        let list = column::<ListArray>(person, name).value(row);
        let strings = list.as_any().downcast_ref::<StringArray>().unwrap();
        strings.iter().map(|s| s.unwrap().to_owned()).collect()
    };
    assert_eq!(items("language", 0), ["en", "de"]);
    assert_eq!(items("email", 0), ["ada@example.org", "ada2@example.org"]);
    assert_eq!(items("language", 1), ["en"]);
}

fn edge_pairs(g: &LdbcGraph, name: &str) -> Vec<(i64, i64)> {
    let tables = g
        .edges
        .get(name)
        .unwrap_or_else(|| panic!("no edge table {name}"));
    let mut pairs = Vec::new();
    for batch in tables {
        assert_eq!(batch.schema().field(0).name(), "src");
        assert_eq!(batch.schema().field(1).name(), "dst");
        let (src, dst) = (
            column::<Int64Array>(batch, "src"),
            column::<Int64Array>(batch, "dst"),
        );
        pairs.extend((0..batch.num_rows()).map(|i| (src.value(i), dst.value(i))));
    }
    pairs.sort_unstable();
    pairs
}

#[test]
fn every_merged_foreign_key_yields_its_edge_table() {
    let g = load();
    let expected: &[(&str, &[(i64, i64)])] = &[
        ("Comment_hasCreator_Person", &[(5000, 1001), (5001, 1000)]),
        ("Comment_isLocatedIn_Country", &[(5000, 20), (5001, 20)]),
        ("Comment_replyOf_Post", &[(5000, 4000)]),
        ("Comment_replyOf_Comment", &[(5001, 5000)]),
        ("Post_hasCreator_Person", &[(4000, 1000)]),
        ("Forum_containerOf_Post", &[(3000, 4000)]),
        ("Post_isLocatedIn_Country", &[(4000, 20)]),
        ("Forum_hasModerator_Person", &[(3000, 1000)]),
        ("Person_isLocatedIn_City", &[(1000, 10), (1001, 10)]),
        ("Organisation_isLocatedIn_Place", &[(1, 10)]),
        ("Place_isPartOf_Place", &[(10, 20), (20, 30)]),
        ("Tag_hasType_TagClass", &[(100, 200)]),
        ("TagClass_isSubclassOf_TagClass", &[(200, 201)]),
    ];
    for (name, pairs) in expected {
        assert_eq!(edge_pairs(&g, name), *pairs, "{name}");
    }
    // Foreign-key edges of dynamic entities keep the row's creationDate.
    let created =
        column::<TimestampMillisecondArray>(&g.edges["Forum_containerOf_Post"][0], "creationDate");
    assert_eq!(created.value(0), 1_338_595_200_000); // 2012-06-02T00:00:00Z
    assert!(
        g.edges["Place_isPartOf_Place"][0]
            .column_by_name("creationDate")
            .is_none()
    );
}

#[test]
fn entity_edge_files_are_renamed_to_src_and_dst() {
    let g = load();
    assert_eq!(edge_pairs(&g, "Person_knows_Person"), [(1000, 1001)]);
    let study = &g.edges["Person_studyAt_University"][0];
    let names: Vec<String> = study
        .schema()
        .fields()
        .iter()
        .map(|f| f.name().clone())
        .collect();
    assert_eq!(names, ["src", "dst", "creationDate", "classYear"]);
}

#[test]
fn row_counts_cover_every_part_file() {
    let g = load();
    assert_eq!(g.entity_rows["Comment"], 2);
    assert_eq!(g.entity_rows["Place"], 3);
    assert_eq!(g.entity_rows.len(), 18);
}

#[test]
fn a_header_that_differs_from_the_declared_schema_is_an_error() {
    let dir = std::env::temp_dir().join(format!("spike-ldbc-header-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&fixture(), &dir);
    std::fs::write(
        dir.join("static/Tag/part-00000.csv"),
        "id|name|url|Extra\n1|a|b|2\n",
    )
    .unwrap();
    let err = load_snapshot(&dir).unwrap_err().to_string();
    assert!(err.contains("header"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_sf1_header_of_person_has_interest_tag_is_accepted() {
    let dir = std::env::temp_dir().join(format!("spike-ldbc-alt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&fixture(), &dir);
    std::fs::write(
        dir.join("dynamic/Person_hasInterest_Tag/part-00000.csv"),
        "creationDate|personId|interestId\n2012-06-01T00:00:00.000+00:00|1000|100\n",
    )
    .unwrap();
    let g = load_snapshot(&dir).unwrap();
    assert_eq!(edge_pairs(&g, "Person_hasInterest_Tag"), [(1000, 100)]);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
