//! `kalq_formula::Catalog` over a `kalq_engine::Engine`: table_columns -> TableInfo,
//! file namespace -> DuckDB schema.

use kalq_engine::{quote_ident, Engine};
use kalq_formula::{Catalog, ColumnInfo, ScalarType, TableInfo, UdfSig};

pub struct EngineCatalog<'a> {
    pub engine: &'a Engine,
    /// Registered scalar UDFs (plugin functions) that formulas may call.
    pub udfs: &'a [UdfSig],
}

impl<'a> EngineCatalog<'a> {
    pub fn new(engine: &'a Engine, udfs: &'a [UdfSig]) -> Self {
        EngineCatalog { engine, udfs }
    }
}

/// Map a DuckDB `data_type` string to the formula scalar type.
pub fn scalar_type(duck: &str) -> ScalarType {
    let t = duck.to_ascii_uppercase();
    if t.starts_with("STRUCT")
        || t.starts_with("MAP")
        || t.starts_with("UNION")
        || t.starts_with("ENUM")
        || t.ends_with(']')
    {
        ScalarType::Any
    } else if t.starts_with("INTERVAL") {
        ScalarType::Duration
    } else if t.starts_with("TIMESTAMP") || t.starts_with("DATETIME") {
        ScalarType::DateTime
    } else if t.starts_with("TIME") {
        ScalarType::Time
    } else if t.starts_with("DATE") {
        ScalarType::Date
    } else if t.starts_with("BOOL") {
        ScalarType::Bool
    } else if t.starts_with("VARCHAR") || t.starts_with("TEXT") || t.starts_with("STRING") {
        ScalarType::Text
    } else if t.contains("INT")
        || t.starts_with("DECIMAL")
        || t.starts_with("NUMERIC")
        || t.starts_with("DOUBLE")
        || t.starts_with("FLOAT")
        || t.starts_with("REAL")
        || t.starts_with("UBIGINT")
    {
        ScalarType::Number
    } else {
        ScalarType::Any
    }
}

impl Catalog for EngineCatalog<'_> {
    fn udf(&self, name: &str) -> Option<UdfSig> {
        self.udfs
            .iter()
            .find(|u| u.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
        let registered = self.engine.tables();
        let schema: Option<String> = match file {
            Some(f) => Some(
                registered
                    .iter()
                    .filter_map(|t| t.schema.as_deref())
                    .find(|s| s.eq_ignore_ascii_case(f))
                    .unwrap_or(f)
                    .to_string(),
            ),
            None => {
                // Prefer the main schema; otherwise the namespace the table was registered in.
                if self.engine.table_columns(None, table).is_some() {
                    None
                } else {
                    registered
                        .iter()
                        .find(|t| t.name.eq_ignore_ascii_case(table) && t.schema.is_some())
                        .and_then(|t| t.schema.clone())
                }
            }
        };
        let cols = self.engine.table_columns(schema.as_deref(), table)?;
        let sql_name = format!(
            "{}.{}",
            quote_ident(schema.as_deref().unwrap_or("main")),
            quote_ident(table)
        );
        Some(TableInfo {
            sql_name,
            columns: cols
                .into_iter()
                .map(|(name, ty)| ColumnInfo {
                    ty: scalar_type(&ty),
                    name,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_mapping() {
        assert_eq!(scalar_type("BIGINT"), ScalarType::Number);
        assert_eq!(scalar_type("DECIMAL(18,3)"), ScalarType::Number);
        assert_eq!(scalar_type("INTERVAL"), ScalarType::Duration);
        assert_eq!(
            scalar_type("TIMESTAMP WITH TIME ZONE"),
            ScalarType::DateTime
        );
        assert_eq!(scalar_type("TIME"), ScalarType::Time);
        assert_eq!(scalar_type("DATE"), ScalarType::Date);
        assert_eq!(scalar_type("BOOLEAN"), ScalarType::Bool);
        assert_eq!(scalar_type("VARCHAR"), ScalarType::Text);
        assert_eq!(scalar_type("STRUCT(a INTEGER)"), ScalarType::Any);
    }
}
