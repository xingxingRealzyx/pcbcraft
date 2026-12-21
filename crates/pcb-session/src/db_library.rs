//! A native database-library document stores a read-only `SQLite` connection and
//! the column mapping used to look up catalog parts. The database stays external.
use crate::library::{Fallible, LibraryResult, text};
use rusqlite::{Connection, OpenFlags, params, types::ValueRef};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[allow(
    clippy::needless_pass_by_value,
    reason = "Result::map_err passes the owned rusqlite error"
)]
fn sql_error(e: rusqlite::Error) -> String {
    e.to_string()
}
fn parent(document: Option<&Path>) -> &Path {
    document.and_then(Path::parent).unwrap_or(Path::new("."))
}
fn open(file: &Path) -> Fallible<Connection> {
    let conn = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("{}: {e}", file.display()))?;
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
        .map_err(sql_error)?;
    Ok(conn)
}
fn tables(conn: &Connection) -> Fallible<Vec<String>> {
    let mut stmt=conn.prepare("SELECT name FROM pragma_table_list WHERE schema='main' AND type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name COLLATE NOCASE,name").map_err(sql_error)?;
    stmt.query_map([], |r| r.get(0))
        .map_err(sql_error)?
        .collect::<Result<_, _>>()
        .map_err(sql_error)
}
#[derive(Clone)]
struct Column {
    name: String,
    declared_type: String,
    pk: u32,
}
fn columns(conn: &Connection, table: &str) -> Fallible<Vec<Column>> {
    if !tables(conn)?.iter().any(|t| t == table) {
        return Err(format!("table not found: {table}"));
    }
    let mut stmt = conn
        .prepare("SELECT name,type,pk FROM pragma_table_xinfo(?) WHERE hidden<>1 ORDER BY cid")
        .map_err(sql_error)?;
    stmt.query_map([table], |r| {
        Ok(Column {
            name: r.get(0)?,
            declared_type: r.get(1)?,
            pk: r.get(2)?,
        })
    })
    .map_err(sql_error)?
    .collect::<Result<_, _>>()
    .map_err(sql_error)
}
fn stored_path<'a>(data: &'a Value, document: Option<&Path>) -> Fallible<(&'a str, PathBuf)> {
    let path = text(&data["connection"], "path")?;
    Ok((path, parent(document).join(path)))
}
fn status(data: &Value, document: Option<&Path>, requested: Option<&str>) -> Value {
    let mapping = data.get("mapping").cloned().unwrap_or_else(|| json!({}));
    let stored = data["connection"]["path"].as_str();
    let mut out = json!({"connected":false,"driver":"sqlite","path":stored,"tables":[],"columns":[],"table":requested.or(mapping["table"].as_str()),"mapping":mapping,"diagnostics":[]});
    let Some(path) = stored else { return out };
    let inspected = (|| -> Fallible<()> {
        let conn = open(&parent(document).join(path))?;
        let ts = tables(&conn)?;
        out["connected"] = json!(true);
        out["tables"] = json!(ts);
        if let Some(table) = requested
            .or(mapping["table"].as_str())
            .or_else(|| ts.first().map(String::as_str))
        {
            let fields = columns(&conn, table)?;
            out["table"] = json!(table);
            out["columns"] = json!(
                fields
                    .iter()
                    .map(|c| json!({"name":c.name,"type":c.declared_type,"primary_key":c.pk}))
                    .collect::<Vec<_>>()
            );
            if mapping["table"] == table {
                for key in ["mpn", "symbol", "footprint"] {
                    let field = text(&mapping, key)?;
                    if !fields.iter().any(|c| c.name == field) {
                        return Err(format!("bound {key} column no longer exists: {field}"));
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = inspected {
        out["diagnostics"] = json!([{"code":if out["connected"]==true{"DATABASE_SCHEMA_CHANGED"}else{"DATABASE_UNAVAILABLE"},"severity":"error","message":e,"path":path}]);
    }
    out
}
fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) if n.unsigned_abs() > 9_007_199_254_740_991 => json!(n.to_string()),
        ValueRef::Integer(n) => json!(n),
        ValueRef::Real(n) if n.is_finite() => json!(n),
        ValueRef::Real(n) => json!({"type":"real","value":n.to_string()}),
        ValueRef::Text(v) => std::str::from_utf8(v).map_or_else(
            |_| json!({"type":"invalid_utf8","bytes":v.len()}),
            |s| json!(s),
        ),
        ValueRef::Blob(v) => json!({"type":"blob","bytes":v.len()}),
    }
}
fn page_size(p: &Value, key: &str, fallback: i64, min: i64, max: i64) -> Fallible<i64> {
    let Some(v) = p.get(key) else {
        return Ok(fallback);
    };
    v.as_i64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{key} must be an integer between {min} and {max}"))
}
fn order_by(
    conn: &Connection,
    table: &str,
    fields: &[Column],
    names: &[&str],
) -> Fallible<Vec<String>> {
    let mut keys: Vec<_> = fields.iter().filter(|c| c.pk != 0).collect();
    keys.sort_by_key(|c| c.pk);
    let mut order: Vec<_> = keys.into_iter().map(|c| identifier(&c.name)).collect();
    let rowid_table: bool = conn
        .query_row(
            "SELECT wr=0 FROM pragma_table_list WHERE schema='main' AND name=?",
            [table],
            |r| r.get(0),
        )
        .map_err(sql_error)?;
    if rowid_table {
        if let Some(rowid) = ["_rowid_", "rowid", "oid"]
            .iter()
            .find(|k| !names.iter().any(|n| n.eq_ignore_ascii_case(k)))
        {
            order.push(identifier(rowid));
        } else {
            order.extend(names.iter().map(|n| identifier(n)));
        }
    }
    Ok(order)
}

fn mapped_parts(
    data: &Value,
    table: &str,
    records: &[Value],
    names: &[&str],
) -> Option<Vec<Value>> {
    let map = &data["mapping"];
    if map["table"] != table {
        return None;
    }
    let lookup = |k: &str| map[k].as_str().filter(|n| names.contains(n));
    let (mpn, symbol, footprint) = (lookup("mpn")?, lookup("symbol")?, lookup("footprint")?);
    Some(
        records
            .iter()
            .map(|r| json!({"mpn":r[mpn],"symbol":r[symbol],"footprint":r[footprint]}))
            .collect(),
    )
}
fn query(data: &Value, document: Option<&Path>, p: &Value) -> Fallible<Value> {
    let (_, path) = stored_path(data, document)?;
    let mut conn = open(&path)?;
    // Count and page belong to the same snapshot while other SQLite clients edit.
    let tx = conn.transaction().map_err(sql_error)?;
    let table = p["table"]
        .as_str()
        .or(data["mapping"]["table"].as_str())
        .ok_or("select a database table")?;
    let fields = columns(&tx, table)?;
    if fields.is_empty() {
        return Err("table has no visible columns".into());
    }
    let names: Vec<_> = fields.iter().map(|c| c.name.as_str()).collect();
    let field = p["field"]
        .as_str()
        .or_else(|| {
            (data["mapping"]["table"] == table)
                .then(|| data["mapping"]["mpn"].as_str())
                .flatten()
        })
        .unwrap_or(names[0]);
    if !names.contains(&field) {
        return Err(format!("unknown search column: {field}"));
    }
    let search = p["text"].as_str().unwrap_or("");
    let offset = page_size(p, "offset", 0, 0, i64::MAX)?;
    let limit = page_size(p, "limit", 25, 1, 200)?;
    let order = order_by(&tx, table, &fields, &names)?;
    // All interpolated identifiers have been resolved against main's table schema.
    // Search text remains a bound SQL value and percent/underscore are literal.
    let from = format!(
        "FROM main.{} WHERE ?1='' OR instr(lower(CAST({} AS TEXT)), lower(?1))>0",
        identifier(table),
        identifier(field)
    );
    let total: i64 = tx
        .query_row(&format!("SELECT count(*) {from}"), [search], |r| r.get(0))
        .map_err(sql_error)?;
    let list = names
        .iter()
        .map(|n| identifier(n))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT {list} {from} ORDER BY {} LIMIT ?2 OFFSET ?3",
        order.join(",")
    );
    let mut stmt = tx.prepare(&sql).map_err(sql_error)?;
    let records: Vec<Value> = stmt
        .query_map(params![search, limit, offset], |r| {
            let mut obj = json!({});
            for (i, n) in names.iter().enumerate() {
                obj[n] = cell(r.get_ref(i)?);
            }
            Ok(obj)
        })
        .map_err(sql_error)?
        .collect::<Result<_, _>>()
        .map_err(sql_error)?;
    Ok(
        json!({"table":table,"field":field,"offset":offset,"limit":limit,"total":total,"columns":names,"rows":records,"parts":mapped_parts(data,table,&records,&names),"mapping":data["mapping"]}),
    )
}
pub(crate) fn request(
    method: &str,
    p: &Value,
    data: &Value,
    document: Option<&Path>,
) -> Fallible<LibraryResult> {
    let mut updated = data.clone();
    match method {
        "database.inspect" => {
            return Ok(LibraryResult {
                value: status(data, document, p["table"].as_str()),
                updated_data: None,
            });
        }
        "database.query" => {
            return Ok(LibraryResult {
                value: query(data, document, p)?,
                updated_data: None,
            });
        }
        "database.connect" => {
            let path = fs::canonicalize(text(p, "path")?).map_err(|e| e.to_string())?;
            let conn = open(&path)?;
            tables(&conn)?;
            let old = data["connection"]["path"]
                .as_str()
                .and_then(|s| parent(document).join(s).canonicalize().ok());
            let rel = document
                .and_then(|_| parent(document).canonicalize().ok())
                .and_then(|base| path.strip_prefix(base).ok())
                .unwrap_or(&path);
            updated["connection"] = json!({"driver":"sqlite","path":rel});
            if old.as_deref() != Some(path.as_path()) {
                updated["mapping"] = json!({});
            }
        }
        "database.bind" => {
            let (_, path) = stored_path(data, document)?;
            let conn = open(&path)?;
            let table = text(p, "table")?;
            let fields = columns(&conn, table)?;
            let mut mapping = json!({"table":table});
            for key in ["mpn", "symbol", "footprint"] {
                let col = text(p, key)?;
                if !fields.iter().any(|c| c.name == col) {
                    return Err(format!("unknown {key} column: {col}"));
                }
                mapping[key] = json!(col);
            }
            updated["mapping"] = mapping;
        }
        _ => return Err(format!("unknown database library command {method}")),
    }
    Ok(LibraryResult {
        value: status(&updated, document, None),
        updated_data: Some(updated),
    })
}

#[cfg(test)]
mod tests {
    use crate::design::DesignSession;
    use rusqlite::Connection;
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn sqlite_mapping_search_and_pagination_survive_save_as_and_reopen() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("catalog.sqlite3");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(r#"CREATE TABLE "Parts catalog" ("MPN" TEXT PRIMARY KEY, symbol TEXT, "foot print" TEXT, datasheet BLOB);
           INSERT INTO "Parts catalog" VALUES ('A_100%', 'Timer', 'SOIC8', X'00FF'), ('A1100', 'Opamp', 'SOT23', NULL), ('B1','Driver','DIP8',NULL);
           CREATE TABLE "Odd""name" (part TEXT);
           INSERT INTO "Odd""name" VALUES ('quoted name');
           CREATE VIEW "display" AS SELECT MPN FROM "Parts catalog";"#).unwrap();
        drop(conn);
        let original = fs::read(&db).unwrap();
        let file = dir.path().join("Parts.DbLib");
        let mut s = DesignSession::default();
        s.request("document.new", json!({"kind":"dblib","name":"Parts"}))
            .unwrap();
        s.request("document.save", json!({"path":file})).unwrap();
        let connected = s.request("database.connect", json!({"path":db})).unwrap();
        assert_eq!(connected["connected"], true);
        assert_eq!(connected["path"], "catalog.sqlite3");
        assert_eq!(connected["tables"], json!(["Odd\"name", "Parts catalog"]));
        let quoted = s
            .request("database.query", json!({"table":"Odd\"name"}))
            .unwrap();
        assert_eq!(quoted["rows"][0]["part"], "quoted name");
        let mapping =
            json!({"table":"Parts catalog","mpn":"MPN","symbol":"symbol","footprint":"foot print"});
        assert_eq!(
            s.request("database.bind", mapping.clone()).unwrap()["mapping"],
            mapping
        );
        let literal = s
            .request("database.query", json!({"text":"_100%"}))
            .unwrap();
        assert_eq!(literal["total"], 1);
        assert_eq!(
            literal["parts"][0],
            json!({"mpn":"A_100%","symbol":"Timer","footprint":"SOIC8"})
        );
        assert_eq!(literal["rows"][0]["MPN"], "A_100%");
        assert_eq!(
            literal["rows"][0]["datasheet"],
            json!({"type":"blob","bytes":2})
        );
        let second = s
            .request("database.query", json!({"limit":1,"offset":1}))
            .unwrap();
        assert_eq!(second["total"], 3);
        assert_eq!(second["rows"][0]["MPN"], "A_100%");
        let filtered = s
            .request("database.query", json!({"text":"dip","field":"foot print"}))
            .unwrap();
        assert_eq!(filtered["rows"][0]["symbol"], "Driver");
        assert!(
            s.request(
                "database.query",
                json!({"table":"Parts catalog; DELETE FROM parts"})
            )
            .is_err()
        );
        assert!(s.request("database.query", json!({"limit":0})).is_err());
        let other = dir.path().join("relocated");
        fs::create_dir(&other).unwrap();
        let copy = other.join("Saved.DbLib");
        s.request("document.save_as", json!({"path":copy})).unwrap();
        s.request("document.close", json!({})).unwrap();
        s.request("document.open", json!({"path":copy})).unwrap();
        assert_eq!(
            s.request("database.inspect", json!({})).unwrap()["mapping"],
            mapping
        );
        assert_eq!(
            s.request("database.query", json!({"limit":2})).unwrap()["total"],
            3
        );
        assert_eq!(fs::read(&db).unwrap(), original);
        fs::remove_file(&db).unwrap();
        let missing = s.request("database.inspect", json!({})).unwrap();
        assert_eq!(missing["connected"], false);
        assert_eq!(missing["diagnostics"][0]["code"], "DATABASE_UNAVAILABLE");
    }
}
