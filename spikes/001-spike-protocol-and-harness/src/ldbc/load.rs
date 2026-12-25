//! Typed Arrow loader for the LDBC BI composite-merged-fk initial snapshot
//! (design D6).
//!
//! Every entity has a declared column list; a file whose header differs is
//! an error, and nothing is inferred. Merged foreign keys become explicit
//! edge tables, and entity edge files are renamed to `src`/`dst`, so every
//! edge table has the same shape. Vertex identity is `(type, id)`: ids are
//! unique within an entity type only.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::builder::{ListBuilder, StringBuilder};
use arrow_array::{
    Array, ArrayRef, Int64Array, RecordBatch, StringArray, TimestampMillisecondArray,
};
use arrow_schema::{DataType, Field, Schema, TimeUnit};

use crate::error::{Error, Result};
use crate::ldbc::fetch::collect_part_files;

/// One entity directory of the snapshot.
struct Entity {
    name: &'static str,
    dir: &'static str,
    columns: &'static [&'static str],
}

/// Headers accepted in place of an entity's declared columns, as
/// `(entity, header)`. Columns are read by position, so only names differ.
/// SF1 names the `Person_hasInterest_Tag` endpoints `personId|interestId`.
const ALTERNATIVE_HEADERS: &[(&str, &[&str])] = &[(
    "Person_hasInterest_Tag",
    &["creationDate", "personId", "interestId"],
)];

const ENTITIES: &[Entity] = &[
    Entity {
        name: "Organisation",
        dir: "static",
        columns: &["id", "type", "name", "url", "LocationPlaceId"],
    },
    Entity {
        name: "Place",
        dir: "static",
        columns: &["id", "name", "url", "type", "PartOfPlaceId"],
    },
    Entity {
        name: "Tag",
        dir: "static",
        columns: &["id", "name", "url", "TypeTagClassId"],
    },
    Entity {
        name: "TagClass",
        dir: "static",
        columns: &["id", "name", "url", "SubclassOfTagClassId"],
    },
    Entity {
        name: "Comment",
        dir: "dynamic",
        columns: &[
            "creationDate",
            "id",
            "locationIP",
            "browserUsed",
            "content",
            "length",
            "CreatorPersonId",
            "LocationCountryId",
            "ParentPostId",
            "ParentCommentId",
        ],
    },
    Entity {
        name: "Forum",
        dir: "dynamic",
        columns: &["creationDate", "id", "title", "ModeratorPersonId"],
    },
    Entity {
        name: "Person",
        dir: "dynamic",
        columns: &[
            "creationDate",
            "id",
            "firstName",
            "lastName",
            "gender",
            "birthday",
            "locationIP",
            "browserUsed",
            "LocationCityId",
            "language",
            "email",
        ],
    },
    Entity {
        name: "Post",
        dir: "dynamic",
        columns: &[
            "creationDate",
            "id",
            "imageFile",
            "locationIP",
            "browserUsed",
            "language",
            "content",
            "length",
            "CreatorPersonId",
            "ContainerForumId",
            "LocationCountryId",
        ],
    },
    Entity {
        name: "Comment_hasTag_Tag",
        dir: "dynamic",
        columns: &["creationDate", "CommentId", "TagId"],
    },
    Entity {
        name: "Forum_hasMember_Person",
        dir: "dynamic",
        columns: &["creationDate", "ForumId", "PersonId"],
    },
    Entity {
        name: "Forum_hasTag_Tag",
        dir: "dynamic",
        columns: &["creationDate", "ForumId", "TagId"],
    },
    Entity {
        name: "Person_hasInterest_Tag",
        dir: "dynamic",
        columns: &["creationDate", "PersonId", "TagId"],
    },
    Entity {
        name: "Person_knows_Person",
        dir: "dynamic",
        columns: &["creationDate", "Person1Id", "Person2Id"],
    },
    Entity {
        name: "Person_likes_Comment",
        dir: "dynamic",
        columns: &["creationDate", "PersonId", "CommentId"],
    },
    Entity {
        name: "Person_likes_Post",
        dir: "dynamic",
        columns: &["creationDate", "PersonId", "PostId"],
    },
    Entity {
        name: "Person_studyAt_University",
        dir: "dynamic",
        columns: &["creationDate", "PersonId", "UniversityId", "classYear"],
    },
    Entity {
        name: "Person_workAt_Company",
        dir: "dynamic",
        columns: &["creationDate", "PersonId", "CompanyId", "workFrom"],
    },
    Entity {
        name: "Post_hasTag_Tag",
        dir: "dynamic",
        columns: &["creationDate", "PostId", "TagId"],
    },
];

/// A merged foreign key turned into an edge table. `reversed` edges point
/// from the referenced entity to the row's entity (a forum contains a post).
struct ForeignKey {
    entity: &'static str,
    column: &'static str,
    edge: &'static str,
    reversed: bool,
}

const FOREIGN_KEYS: &[ForeignKey] = &[
    ForeignKey {
        entity: "Comment",
        column: "CreatorPersonId",
        edge: "Comment_hasCreator_Person",
        reversed: false,
    },
    ForeignKey {
        entity: "Comment",
        column: "LocationCountryId",
        edge: "Comment_isLocatedIn_Country",
        reversed: false,
    },
    ForeignKey {
        entity: "Comment",
        column: "ParentPostId",
        edge: "Comment_replyOf_Post",
        reversed: false,
    },
    ForeignKey {
        entity: "Comment",
        column: "ParentCommentId",
        edge: "Comment_replyOf_Comment",
        reversed: false,
    },
    ForeignKey {
        entity: "Post",
        column: "CreatorPersonId",
        edge: "Post_hasCreator_Person",
        reversed: false,
    },
    ForeignKey {
        entity: "Post",
        column: "ContainerForumId",
        edge: "Forum_containerOf_Post",
        reversed: true,
    },
    ForeignKey {
        entity: "Post",
        column: "LocationCountryId",
        edge: "Post_isLocatedIn_Country",
        reversed: false,
    },
    ForeignKey {
        entity: "Forum",
        column: "ModeratorPersonId",
        edge: "Forum_hasModerator_Person",
        reversed: false,
    },
    ForeignKey {
        entity: "Person",
        column: "LocationCityId",
        edge: "Person_isLocatedIn_City",
        reversed: false,
    },
    ForeignKey {
        entity: "Organisation",
        column: "LocationPlaceId",
        edge: "Organisation_isLocatedIn_Place",
        reversed: false,
    },
    ForeignKey {
        entity: "Place",
        column: "PartOfPlaceId",
        edge: "Place_isPartOf_Place",
        reversed: false,
    },
    ForeignKey {
        entity: "Tag",
        column: "TypeTagClassId",
        edge: "Tag_hasType_TagClass",
        reversed: false,
    },
    ForeignKey {
        entity: "TagClass",
        column: "SubclassOfTagClassId",
        edge: "TagClass_isSubclassOf_TagClass",
        reversed: false,
    },
];

/// Columns split on `;` into `List<Utf8>`, as `(entity, column)`.
const LIST_COLUMNS: &[(&str, &str)] = &[("Person", "language"), ("Person", "email")];

/// The loaded snapshot.
#[derive(Debug, Clone)]
pub struct LdbcGraph {
    /// Vertex entity tables as read, merged foreign-key columns included.
    pub vertices: BTreeMap<String, Vec<RecordBatch>>,
    /// Edge tables: `src`, `dst`, then `creationDate` and attributes when
    /// present.
    pub edges: BTreeMap<String, Vec<RecordBatch>>,
    /// Rows read per entity directory, for checks against line counts.
    pub entity_rows: BTreeMap<String, u64>,
}

impl LdbcGraph {
    /// Total rows of a vertex or edge table.
    pub fn rows(tables: &[RecordBatch]) -> u64 {
        tables.iter().map(|b| b.num_rows() as u64).sum()
    }
}

/// Time zone of the parse schema. `arrow-csv` accepts only offset zones
/// without `chrono-tz`; columns are relabelled to "UTC" after parsing, which
/// changes no value because timestamps are stored as UTC epoch milliseconds.
const PARSE_TZ: &str = "+00:00";

/// The Arrow type a column is parsed as. Declared types (design D6) differ
/// only for list columns, split after parsing, and timestamps, relabelled
/// to "UTC".
fn parse_type(entity: &str, column: &str) -> DataType {
    if LIST_COLUMNS.contains(&(entity, column)) {
        return DataType::Utf8;
    }
    match column {
        "creationDate" => DataType::Timestamp(TimeUnit::Millisecond, Some(PARSE_TZ.into())),
        "birthday" => DataType::Date32,
        "length" | "classYear" | "workFrom" => DataType::Int32,
        c if c == "id" || c.ends_with("Id") => DataType::Int64,
        _ => DataType::Utf8,
    }
}

fn is_edge_entity(name: &str) -> bool {
    name.contains('_')
}

/// Loads every entity of an `initial_snapshot` directory.
pub fn load_snapshot(snapshot: &Path) -> Result<LdbcGraph> {
    let mut graph = LdbcGraph {
        vertices: BTreeMap::new(),
        edges: BTreeMap::new(),
        entity_rows: BTreeMap::new(),
    };
    for entity in ENTITIES {
        let batches = read_entity(snapshot, entity)?;
        graph
            .entity_rows
            .insert(entity.name.to_owned(), LdbcGraph::rows(&batches));
        if is_edge_entity(entity.name) {
            let renamed = batches
                .iter()
                .map(rename_endpoints)
                .collect::<Result<Vec<_>>>()?;
            graph.edges.insert(entity.name.to_owned(), renamed);
        } else {
            graph.vertices.insert(entity.name.to_owned(), batches);
        }
    }
    for fk in FOREIGN_KEYS {
        let source = graph
            .vertices
            .get(fk.entity)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let edges = source
            .iter()
            .map(|b| foreign_key_edges(b, fk))
            .collect::<Result<Vec<_>>>()?;
        graph.edges.insert(fk.edge.to_owned(), edges);
    }
    Ok(graph)
}

/// Reads all part files of one entity with its declared schema.
fn read_entity(snapshot: &Path, entity: &Entity) -> Result<Vec<RecordBatch>> {
    let dir = snapshot.join(entity.dir).join(entity.name);
    let mut parts = Vec::new();
    collect_part_files(&dir, &mut parts)?;
    if parts.is_empty() {
        return Err(Error::Layout(format!("no part files in {}", dir.display())));
    }
    parts.sort();
    let fields: Vec<Field> = entity
        .columns
        .iter()
        .map(|c| Field::new(*c, parse_type(entity.name, c), true))
        .collect();
    let schema = Arc::new(Schema::new(fields));
    let mut batches = Vec::new();
    for part in &parts {
        check_header(part, entity)?;
        let file = File::open(part).map_err(Error::io(part))?;
        // LDBC files are unquoted; NUL as the quote byte disables quoting,
        // since NUL never occurs in the text.
        let reader = arrow_csv::ReaderBuilder::new(schema.clone())
            .with_header(true)
            .with_delimiter(b'|')
            .with_quote(b'\0')
            .with_batch_size(64 * 1024)
            .build(file)
            .map_err(|e| Error::Layout(format!("{}: {e}", part.display())))?;
        for batch in reader {
            let batch = batch.map_err(|e| Error::Layout(format!("{}: {e}", part.display())))?;
            batches.push(declared_types(entity.name, batch)?);
        }
    }
    Ok(batches)
}

fn check_header(part: &PathBuf, entity: &Entity) -> Result<()> {
    let mut line = String::new();
    BufReader::new(File::open(part).map_err(Error::io(part))?)
        .read_line(&mut line)
        .map_err(Error::io(part))?;
    let found: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('|').collect();
    let accepted = found == entity.columns
        || ALTERNATIVE_HEADERS
            .iter()
            .any(|(name, header)| *name == entity.name && found == *header);
    if !accepted {
        return Err(Error::Layout(format!(
            "{}: header {found:?}, expected {:?}",
            part.display(),
            entity.columns
        )));
    }
    Ok(())
}

/// Converts parsed columns to their declared types: `;`-separated text to
/// `List<Utf8>`, and timestamps relabelled from `+00:00` to "UTC".
fn declared_types(entity: &str, batch: RecordBatch) -> Result<RecordBatch> {
    let schema = batch.schema();
    let mut fields = Vec::with_capacity(schema.fields().len());
    let mut columns: Vec<ArrayRef> = Vec::with_capacity(schema.fields().len());
    for (field, column) in schema.fields().iter().zip(batch.columns()) {
        if let Some(ts) = column.as_any().downcast_ref::<TimestampMillisecondArray>() {
            let utc = ts.clone().with_timezone("UTC");
            fields.push(Field::new(field.name(), utc.data_type().clone(), true));
            columns.push(Arc::new(utc));
            continue;
        }
        if !LIST_COLUMNS.contains(&(entity, field.name().as_str())) {
            fields.push(field.as_ref().clone());
            columns.push(column.clone());
            continue;
        }
        let text = column
            .as_any()
            .downcast_ref::<StringArray>()
            .ok_or_else(|| Error::Layout(format!("{entity}.{} is not text", field.name())))?;
        let mut builder = ListBuilder::new(StringBuilder::new());
        for value in text.iter() {
            match value {
                Some(v) => {
                    for item in v.split(';') {
                        builder.values().append_value(item);
                    }
                    builder.append(true);
                }
                None => builder.append(false),
            }
        }
        let list = builder.finish();
        fields.push(Field::new(field.name(), list.data_type().clone(), true));
        columns.push(Arc::new(list));
    }
    Ok(RecordBatch::try_new(
        Arc::new(Schema::new(fields)),
        columns,
    )?)
}

/// Renames an entity edge file's two endpoint columns to `src` and `dst`.
fn rename_endpoints(batch: &RecordBatch) -> Result<RecordBatch> {
    let schema = batch.schema();
    // Entity edge files are `creationDate`, source id, target id, attributes.
    let fields: Vec<Field> = schema
        .fields()
        .iter()
        .enumerate()
        .map(|(i, f)| match i {
            1 => f.as_ref().clone().with_name("src"),
            2 => f.as_ref().clone().with_name("dst"),
            _ => f.as_ref().clone(),
        })
        .collect();
    // Put src and dst first, matching the foreign-key edge tables.
    let order = [1, 2, 0].into_iter().chain(3..fields.len());
    let (fields, columns): (Vec<Field>, Vec<ArrayRef>) = order
        .map(|i| (fields[i].clone(), batch.column(i).clone()))
        .unzip();
    Ok(RecordBatch::try_new(
        Arc::new(Schema::new(fields)),
        columns,
    )?)
}

/// The edge table of one merged foreign key; rows with a null key have no
/// edge.
fn foreign_key_edges(batch: &RecordBatch, fk: &ForeignKey) -> Result<RecordBatch> {
    let ids = int64(batch, "id")?;
    let keys = int64(batch, fk.column)?;
    let dates = batch
        .column_by_name("creationDate")
        .map(|c| {
            c.as_any()
                .downcast_ref::<TimestampMillisecondArray>()
                .ok_or_else(|| {
                    Error::Layout(format!(
                        "{}.creationDate is not a millisecond timestamp",
                        fk.entity
                    ))
                })
        })
        .transpose()?;
    let (mut src, mut dst, mut created) = (Vec::new(), Vec::new(), Vec::new());
    for row in 0..batch.num_rows() {
        if keys.is_null(row) || ids.is_null(row) {
            continue;
        }
        let (from, to) = if fk.reversed {
            (keys.value(row), ids.value(row))
        } else {
            (ids.value(row), keys.value(row))
        };
        src.push(from);
        dst.push(to);
        if let Some(dates) = dates {
            created.push(dates.is_valid(row).then(|| dates.value(row)));
        }
    }
    let mut fields = vec![
        Field::new("src", DataType::Int64, false),
        Field::new("dst", DataType::Int64, false),
    ];
    let mut columns: Vec<ArrayRef> = vec![
        Arc::new(Int64Array::from(src)),
        Arc::new(Int64Array::from(dst)),
    ];
    if dates.is_some() {
        let created = TimestampMillisecondArray::from(created).with_timezone("UTC");
        fields.push(Field::new(
            "creationDate",
            created.data_type().clone(),
            true,
        ));
        columns.push(Arc::new(created));
    }
    Ok(RecordBatch::try_new(
        Arc::new(Schema::new(fields)),
        columns,
    )?)
}

fn int64<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a Int64Array> {
    batch
        .column_by_name(name)
        .and_then(|c| c.as_any().downcast_ref::<Int64Array>())
        .ok_or_else(|| Error::Layout(format!("missing Int64 column {name}")))
}
