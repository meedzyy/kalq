//! Relational lowering for Excel dynamic arrays. All data work stays in DuckDB.
use crate::parser::{ColSel, Node, NodeKind, RefNode, Spec};
use crate::util::quote_ident;
use crate::{
    Catalog, ColumnInfo, CompileOptions, Compiled, ErrorCode, FormulaError, Grain, ScalarType,
    Span, TableInfo,
};
type Result<T> = std::result::Result<T, FormulaError>;
const NAMES: &[&str] = &[
    "FILTER",
    "SORT",
    "SORTBY",
    "UNIQUE",
    "TAKE",
    "DROP",
    "CHOOSECOLS",
    "VSTACK",
    "HSTACK",
    "GROUPBY",
    "PIVOTBY",
    "TOPN",
    "SEQUENCE",
];
pub fn names() -> &'static [&'static str] {
    NAMES
}
pub(crate) fn is_table_formula(node: &Node) -> bool {
    table_call(node)
}

fn table_call(node: &Node) -> bool {
    let NodeKind::Call { name, args } = &node.kind else {
        return false;
    };
    NAMES.contains(&name.to_uppercase().as_str())
        || (name.eq_ignore_ascii_case("INDEX")
            && [1, 2].iter().any(|i| {
                matches!(
                    args.get(*i).and_then(Option::as_ref).map(|n| &n.kind),
                    Some(NodeKind::Num(0.0))
                )
            }))
}
fn error(message: impl Into<String>) -> FormulaError {
    FormulaError::new(ErrorCode::Value, message, Span::default())
}
// Reuse scalar binding so grouped aggregates retain Excel's type/coercion rules.
fn aggregate_value(
    function: &str,
    column: &ColumnInfo,
    sql_name: &str,
) -> Result<(String, ScalarType)> {
    struct Values(TableInfo);
    impl Catalog for Values {
        fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
            (file.is_none() && table == "_values").then(|| self.0.clone())
        }
    }
    let catalog = Values(TableInfo {
        sql_name: sql_name.into(),
        columns: vec![column.clone()],
    });
    let span = Span::default();
    let reference = Node {
        span,
        kind: NodeKind::Ref(RefNode {
            source: None,
            table: Some("_values".into()),
            spec: Some(Spec {
                this_row: false,
                cols: ColSel::One(column.name.clone()),
            }),
        }),
    };
    let node = Node {
        span,
        kind: NodeKind::Call {
            name: function.into(),
            args: vec![Some(reference)],
        },
    };
    let opts = CompileOptions::default();
    let ir = crate::bind::Binder::new(&catalog, &opts).bind_root(&node)?;
    let sql = crate::sql::generate(&ir)?;
    Ok((sql.value, ir.ty.scalar))
}
#[derive(Clone)]
struct Relation {
    sql: String,
    columns: Vec<ColumnInfo>,
    host: Option<String>,
}
struct Lower<'a> {
    catalog: &'a dyn Catalog,
    opts: &'a CompileOptions<'a>,
}
impl Lower<'_> {
    fn integer(&self, node: &Node) -> Result<i64> {
        match &node.kind {
            NodeKind::Num(n) if n.is_finite() && n.fract() == 0. && n.abs() < i32::MAX as f64 => {
                Ok(*n as i64)
            }
            NodeKind::Unary(crate::parser::UnOp::Neg, n) => Ok(-self.integer(n)?),
            _ => Err(error("expected a constant integer")),
        }
    }
    fn number(&self, node: &Node) -> Result<f64> {
        match &node.kind {
            NodeKind::Num(n) => Ok(*n),
            NodeKind::Unary(crate::parser::UnOp::Neg, n) => Ok(-self.number(n)?),
            _ => Err(error("expected a constant number")),
        }
    }
    fn reference(&self, node: &Node) -> Result<Relation> {
        let (file, table, spec) = match &node.kind {
            NodeKind::Name(n) => (None, n.as_str(), None),
            NodeKind::Ref(r) => (
                r.source.as_deref(),
                r.table
                    .as_deref()
                    .or(self.opts.current_table)
                    .ok_or_else(|| error("table reference required"))?,
                r.spec.as_ref(),
            ),
            _ => return Err(error("expected a table or range")),
        };
        let info = self
            .catalog
            .resolve_table(file, table)
            .ok_or_else(|| error(format!("unknown table {table}")))?;
        let columns = match spec.map(|s| &s.cols) {
            None | Some(ColSel::None) => info.columns,
            Some(ColSel::One(name)) => vec![info
                .columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(name))
                .cloned()
                .ok_or_else(|| error(format!("unknown column {name}")))?],
            Some(ColSel::Range(a, b)) => {
                let a = info
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(a))
                    .ok_or_else(|| error("unknown first column"))?;
                let b = info
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(b))
                    .ok_or_else(|| error("unknown last column"))?;
                if a > b {
                    return Err(error("reversed column span"));
                }
                info.columns[a..=b].to_vec()
            }
        };
        let selected = columns
            .iter()
            .map(|c| quote_ident(&c.name))
            .collect::<Vec<_>>()
            .join(",");
        Ok(Relation {
            sql: format!("SELECT {selected} FROM {}", info.sql_name),
            columns,
            host: Some(table.into()),
        })
    }
    fn row_expr(&self, node: &Node, rel: &Relation) -> Result<String> {
        fn current(n: &mut Node, host: Option<&str>) -> Result<()> {
            match &mut n.kind {
                NodeKind::Ref(r) => {
                    if r.table
                        .as_deref()
                        .is_some_and(|t| host.is_some_and(|h| !t.eq_ignore_ascii_case(h)))
                    {
                        return Err(error("array columns must refer to the same table"));
                    }
                    r.table = None;
                    r.source = None;
                    if let Some(s) = &mut r.spec {
                        s.this_row = true;
                    }
                }
                NodeKind::Unary(_, a) => current(a, host)?,
                NodeKind::Binary(_, a, b) => {
                    current(a, host)?;
                    current(b, host)?;
                }
                NodeKind::Call { args, .. } => {
                    for a in args.iter_mut().flatten() {
                        current(a, host)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        struct Local<'a> {
            base: &'a dyn Catalog,
            info: TableInfo,
        }
        impl Catalog for Local<'_> {
            fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
                if table == "__array" {
                    Some(self.info.clone())
                } else {
                    self.base.resolve_table(file, table)
                }
            }
            fn udf(&self, name: &str) -> Option<crate::UdfSig> {
                self.base.udf(name)
            }
            fn measures(&self) -> Vec<crate::MeasureInfo> {
                self.base.measures()
            }
            fn resolve_measure(&self, name: &str) -> Option<crate::MeasureInfo> {
                self.base.resolve_measure(name)
            }
        }
        let local = Local {
            base: self.catalog,
            info: TableInfo {
                sql_name: "__array".into(),
                columns: rel.columns.clone(),
            },
        };
        let mut n = node.clone();
        current(&mut n, rel.host.as_deref())?;
        let mut binder = crate::bind::Binder::new(
            &local,
            &CompileOptions {
                current_table: Some("__array"),
                output_name: None,
            },
        );
        let ir = binder.bind_root(&n)?;
        Ok(crate::sql::generate(&ir)?.value)
    }
    fn relation(&self, node: &Node) -> Result<Relation> {
        let NodeKind::Call { name, args } = &node.kind else {
            return self.reference(node);
        };
        let name = name.to_uppercase();
        let arg = |i: usize| {
            args.get(i)
                .and_then(Option::as_ref)
                .ok_or_else(|| error(format!("{name}: argument {} required", i + 1)))
        };
        let arity = |min, max| {
            if args.len() < min || args.len() > max {
                Err(error(format!("{name}: expected {min}..{max} arguments")))
            } else {
                Ok(())
            }
        };
        if name == "INDEX" {
            arity(2, 3)?;
            let mut rel = self.relation(arg(0)?)?;
            let row = self.integer(arg(1)?)?;
            let column = args
                .get(2)
                .and_then(Option::as_ref)
                .map(|n| self.integer(n))
                .transpose()?
                .unwrap_or(if rel.columns.len() == 1 { 1 } else { 0 });
            if row < 0 || column < 0 || column as usize > rel.columns.len() {
                return Err(FormulaError::new(
                    ErrorCode::Ref,
                    "INDEX position outside array",
                    node.span,
                ));
            }
            let selected = if column == 0 {
                rel.columns.clone()
            } else {
                vec![rel.columns[column as usize - 1].clone()]
            };
            let fields = selected
                .iter()
                .map(|c| quote_ident(&c.name))
                .collect::<Vec<_>>()
                .join(",");
            rel.sql = if row == 0 {
                format!("SELECT {fields} FROM ({})", rel.sql)
            } else {
                format!("SELECT {fields} FROM (SELECT *, row_number() OVER () AS __index_row FROM ({})) WHERE __index_row={row}",rel.sql)
            };
            rel.columns = selected;
            return Ok(rel);
        }
        if name == "SEQUENCE" {
            arity(1, 4)?;
            let rows = self.integer(arg(0)?)?;
            let cols = args
                .get(1)
                .and_then(Option::as_ref)
                .map(|n| self.integer(n))
                .transpose()?
                .unwrap_or(1);
            if rows < 1 || !(1..=16384).contains(&cols) {
                return Err(error(
                    "SEQUENCE dimensions must be positive (at most 16384 columns)",
                ));
            }
            let start = args
                .get(2)
                .and_then(Option::as_ref)
                .map(|n| self.number(n))
                .transpose()?
                .unwrap_or(1.);
            let step = args
                .get(3)
                .and_then(Option::as_ref)
                .map(|n| self.number(n))
                .transpose()?
                .unwrap_or(1.);
            let columns = (0..cols)
                .map(|i| ColumnInfo {
                    name: format!("Column{}", i + 1),
                    ty: ScalarType::Number,
                })
                .collect::<Vec<_>>();
            let selected = columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    format!(
                        "{start} + (i*{cols}+{i})*{step} AS {}",
                        quote_ident(&c.name)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            return Ok(Relation {
                sql: format!("SELECT {selected} FROM range({rows}) AS r(i)"),
                columns,
                host: None,
            });
        }
        if matches!(name.as_str(), "VSTACK" | "HSTACK") {
            arity(2, 255)?;
            let parts = args
                .iter()
                .map(|a| self.relation(a.as_ref().ok_or_else(|| error("missing stack array"))?))
                .collect::<Result<Vec<_>>>()?;
            let mut columns = parts[0].columns.clone();
            let sql = if name == "VSTACK" {
                for p in &parts {
                    if p.columns.len() != columns.len() {
                        return Err(error("VSTACK arrays must have the same width"));
                    }
                }
                parts
                    .iter()
                    .map(|p| format!("({})", p.sql))
                    .collect::<Vec<_>>()
                    .join(" UNION ALL ")
            } else {
                columns.clear();
                let mut selects = vec![];
                let mut sources = vec![];
                for (i, p) in parts.iter().enumerate() {
                    sources.push(format!(
                        "(SELECT *, row_number() OVER () AS __pos FROM ({})) AS a{i}",
                        p.sql
                    ));
                    for c in &p.columns {
                        let mut out = c.clone();
                        if columns
                            .iter()
                            .any(|x: &ColumnInfo| x.name.eq_ignore_ascii_case(&out.name))
                        {
                            out.name = format!("{}_{}", out.name, i + 1);
                        }
                        selects.push(format!(
                            "a{i}.{} AS {}",
                            quote_ident(&c.name),
                            quote_ident(&out.name)
                        ));
                        columns.push(out);
                    }
                }
                format!(
                    "SELECT {} FROM {} ORDER BY a0.__pos",
                    selects.join(","),
                    sources
                        .join(" JOIN ")
                        .replace(" JOIN ", " POSITIONAL JOIN ")
                )
            };
            return Ok(Relation {
                sql,
                columns,
                host: parts[0].host.clone(),
            });
        }
        if matches!(name.as_str(), "GROUPBY" | "PIVOTBY") {
            let pivot = name == "PIVOTBY";
            arity(if pivot { 4 } else { 3 }, if pivot { 11 } else { 8 })?;
            let rows = self.reference(arg(0)?)?;
            let values = self.reference(arg(if pivot { 2 } else { 1 })?)?;
            let cols = if pivot {
                Some(self.reference(arg(1)?)?)
            } else {
                None
            };
            if rows.host != values.host || cols.as_ref().is_some_and(|c| c.host != rows.host) {
                return Err(error("all grouping ranges must share a table"));
            }
            let function = match &arg(if pivot { 3 } else { 2 })?.kind {
                NodeKind::Name(n) | NodeKind::Str(n) => n.to_uppercase(),
                _ => return Err(error("aggregation must be a LAMBDA-free name")),
            };
            if !matches!(
                function.as_str(),
                "SUM" | "AVERAGE" | "COUNT" | "MEDIAN" | "MIN" | "MAX" | "ROWS" | "COUNTA"
            ) {
                return Err(error(
                    "aggregation must be SUM, AVERAGE, COUNT, MEDIAN, MIN, MAX, ROWS or COUNTA",
                ));
            }
            let base = self
                .catalog
                .resolve_table(None, rows.host.as_deref().unwrap())
                .ok_or_else(|| error("missing source"))?;
            let opt = |i, default| {
                args.get(i)
                    .and_then(Option::as_ref)
                    .map(|n| self.integer(n))
                    .transpose()
                    .map(|v| v.unwrap_or(default))
            };
            let headers = opt(if pivot { 4 } else { 3 }, 0)?;
            if ![0, 2].contains(&headers) {
                return Err(error(
                    "structured ranges have no data header row; field_headers must be 0 or 2",
                ));
            }
            let depth = opt(if pivot { 5 } else { 4 }, rows.columns.len() as i64)?;
            let col_depth = if pivot {
                opt(7, cols.as_ref().unwrap().columns.len() as i64)?
            } else {
                0
            };
            if depth.unsigned_abs() > rows.columns.len() as u64
                || cols
                    .as_ref()
                    .is_some_and(|c| col_depth.unsigned_abs() > c.columns.len() as u64)
            {
                return Err(error("total depth exceeds field levels"));
            }
            let sort = opt(if pivot { 6 } else { 5 }, 1)?;
            if sort == 0 || sort.unsigned_abs() as usize > rows.columns.len() + values.columns.len()
            {
                return Err(error("sort_order outside grouped fields"));
            }
            let col_sort = if pivot { opt(8, 1)? } else { 1 };
            if col_sort != 1 {
                return Err(error(
                    "PIVOTBY col_sort_order currently supports ascending field order only",
                ));
            }
            if pivot && opt(10, 0)? != 0 {
                return Err(error(
                    "relative_to requires an aggregation with two arguments",
                ));
            }
            let mut source = format!("SELECT * FROM {}", base.sql_name);
            if let Some(filter) = args.get(if pivot { 9 } else { 6 }).and_then(Option::as_ref) {
                let relation = Relation {
                    sql: source.clone(),
                    columns: base.columns.clone(),
                    host: rows.host.clone(),
                };
                source = format!(
                    "SELECT * FROM ({source}) AS t WHERE {}",
                    self.row_expr(filter, &relation)?
                );
            }
            if !pivot && opt(7, 0)? != 0 {
                return Err(error(
                    "GROUPBY field_relationship currently supports hierarchy only",
                ));
            }
            let keys = rows
                .columns
                .iter()
                .map(|c| quote_ident(&c.name))
                .collect::<Vec<_>>();
            let ckeys = cols
                .as_ref()
                .map(|c| {
                    c.columns
                        .iter()
                        .map(|c| quote_ident(&c.name))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            fn levels(len: usize, depth: i64) -> Vec<usize> {
                let mut out = vec![len];
                if depth != 0 {
                    out.push(0);
                    for i in 1..depth.unsigned_abs() as usize {
                        out.push(len - i);
                    }
                }
                out
            }
            let mut sets = vec![];
            for r in levels(keys.len(), depth) {
                for c in levels(ckeys.len(), col_depth) {
                    let fields = keys[..r]
                        .iter()
                        .chain(ckeys[..c].iter())
                        .cloned()
                        .collect::<Vec<_>>();
                    sets.push(format!("({})", fields.join(",")));
                }
            }
            let labels = keys
                .iter()
                .chain(ckeys.iter())
                .map(|k| {
                    let value = if ckeys.contains(k) {
                        format!("coalesce(CAST({k} AS VARCHAR),'')")
                    } else {
                        format!("CAST({k} AS VARCHAR)")
                    };
                    format!("CASE WHEN grouping({k})=1 THEN 'Total' ELSE {value} END AS {k}")
                })
                .collect::<Vec<_>>()
                .join(",");
            let mut metrics = Vec::new();
            let mut aggs = Vec::new();
            for column in &values.columns {
                let (value, ty) = aggregate_value(&function, column, &base.sql_name)?;
                let mut name = column.name.clone();
                if rows
                    .columns
                    .iter()
                    .chain(metrics.iter())
                    .any(|c: &ColumnInfo| c.name.eq_ignore_ascii_case(&name))
                {
                    name = format!("{}_{}", column.name, function.to_ascii_lowercase());
                    let stem = name.clone();
                    let mut suffix = 2;
                    while rows
                        .columns
                        .iter()
                        .chain(metrics.iter())
                        .any(|c| c.name.eq_ignore_ascii_case(&name))
                    {
                        name = format!("{stem}_{suffix}");
                        suffix += 1;
                    }
                }
                aggs.push(format!("{value} AS {}", quote_ident(&name)));
                metrics.push(ColumnInfo { name, ty });
            }
            let aggs = aggs.join(",");
            let grouping = keys
                .iter()
                .map(|k| format!("grouping({k})"))
                .collect::<Vec<_>>()
                .join("+");
            let grouped=format!("SELECT {labels},{aggs}, {grouping} AS __total FROM ({source}) AS t GROUP BY GROUPING SETS ({})",sets.join(","));
            let direction = if sort < 0 { "DESC" } else { "ASC" };
            let total_order = if depth < 0 { "DESC" } else { "ASC" };
            let sql = if pivot {
                let uses = metrics
                    .iter()
                    .map(|c| {
                        format!(
                            "first({}) AS {}",
                            quote_ident(&c.name),
                            quote_ident(&c.name)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!("SELECT * EXCLUDE (__total) FROM (PIVOT ({grouped}) ON {} USING {uses} GROUP BY {},__total) ORDER BY __total {total_order}, 1 {direction}",ckeys.join(","),keys.join(","))
            } else {
                format!("SELECT * EXCLUDE (__total) FROM ({grouped}) ORDER BY __total {total_order}, {} {direction}",sort.unsigned_abs())
            };
            let mut columns = rows.columns;
            for column in &mut columns {
                column.ty = ScalarType::Text;
            }
            columns.extend(metrics);
            return Ok(Relation {
                sql,
                columns,
                host: rows.host,
            });
        }
        let mut rel = self.relation(arg(if name == "TOPN" { 1 } else { 0 })?)?;
        let array_node = arg(if name == "TOPN" { 1 } else { 0 })?;
        let aligned = if matches!(name.as_str(), "FILTER" | "SORTBY" | "TOPN")
            && matches!(array_node.kind, NodeKind::Name(_) | NodeKind::Ref(_))
        {
            let info = rel
                .host
                .as_deref()
                .and_then(|h| self.catalog.resolve_table(None, h))
                .ok_or_else(|| error("array source not found"))?;
            Relation {
                sql: format!("SELECT * FROM {}", info.sql_name),
                columns: info.columns,
                host: rel.host.clone(),
            }
        } else {
            rel.clone()
        };
        let source = format!("({}) AS t", aligned.sql);
        let selected_array = rel
            .columns
            .iter()
            .map(|c| format!("t.{}", quote_ident(&c.name)))
            .collect::<Vec<_>>()
            .join(",");
        rel.sql = match name.as_str() {
            "FILTER" => {
                arity(2, 3)?;
                let filtered = format!(
                    "SELECT {selected_array} FROM {source} WHERE {}",
                    self.row_expr(arg(1)?, &aligned)?
                );
                if let Some(fallback) = args.get(2).and_then(Option::as_ref) {
                    let value = self.row_expr(fallback, &rel)?;
                    let fields = rel
                        .columns
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            format!(
                                "{} AS {}",
                                if i == 0 { value.clone() } else { "NULL".into() },
                                quote_ident(&c.name)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("WITH filtered AS ({filtered}) SELECT * FROM filtered UNION ALL SELECT {fields} WHERE NOT EXISTS (SELECT 1 FROM filtered)")
                } else {
                    let fields = rel
                        .columns
                        .iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let value = if i == 0 {
                                "error('#CALC! FILTER returned no rows; supply if_empty')"
                            } else {
                                "NULL"
                            };
                            format!("{value} AS {}", quote_ident(&c.name))
                        })
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("WITH filtered AS ({filtered}) SELECT * FROM filtered UNION ALL SELECT {fields} WHERE NOT EXISTS (SELECT 1 FROM filtered)")
                }
            }
            "UNIQUE" => {
                arity(1, 3)?;
                if let Some(n) = args.get(1).and_then(Option::as_ref) {
                    if !matches!(n.kind, NodeKind::Bool(false)) {
                        return Err(error(
                            "UNIQUE by_col=TRUE is not supported for relational tables",
                        ));
                    }
                }
                let once = match args.get(2).and_then(Option::as_ref).map(|n| &n.kind) {
                    None | Some(NodeKind::Bool(false)) => false,
                    Some(NodeKind::Bool(true)) => true,
                    _ => return Err(error("UNIQUE exactly_once must be Boolean")),
                };
                let keys = rel
                    .columns
                    .iter()
                    .map(|c| {
                        if c.ty == ScalarType::Text {
                            format!("lower({})", quote_ident(&c.name))
                        } else {
                            quote_ident(&c.name)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                if once {
                    format!(
                        "SELECT * FROM {source} QUALIFY count(*) OVER (PARTITION BY {keys}) = 1"
                    )
                } else {
                    format!("SELECT * FROM {source} QUALIFY row_number() OVER (PARTITION BY {keys}) = 1")
                }
            }

            "SORT" => {
                arity(1, 3)?;
                let i = args
                    .get(1)
                    .and_then(Option::as_ref)
                    .map(|n| self.integer(n))
                    .transpose()?
                    .unwrap_or(1);
                let dir = args
                    .get(2)
                    .and_then(Option::as_ref)
                    .map(|n| self.integer(n))
                    .transpose()?
                    .unwrap_or(1);
                if i < 1 || i as usize > rel.columns.len() || ![-1, 1].contains(&dir) {
                    return Err(error("SORT index outside array or invalid order"));
                }
                format!(
                    "SELECT * FROM {source} ORDER BY {i} {} NULLS LAST",
                    if dir == 1 { "ASC" } else { "DESC" }
                )
            }
            "SORTBY" => {
                arity(2, 255)?;
                let mut sorts = vec![];
                let mut i = 1;
                while i < args.len() {
                    let expr = self.row_expr(arg(i)?, &aligned)?;
                    let dir = args
                        .get(i + 1)
                        .and_then(Option::as_ref)
                        .map(|n| self.integer(n))
                        .transpose()?
                        .unwrap_or(1);
                    if ![-1, 1].contains(&dir) {
                        return Err(error("SORTBY order must be 1 or -1"));
                    }
                    sorts.push(format!(
                        "{expr} {} NULLS LAST",
                        if dir == 1 { "ASC" } else { "DESC" }
                    ));
                    i += 2;
                }
                format!(
                    "SELECT {selected_array} FROM {source} ORDER BY {}",
                    sorts.join(",")
                )
            }
            "TAKE" | "DROP" => {
                arity(2, 3)?;
                let n = self.integer(arg(1)?)?;
                if n == 0 && name == "TAKE" {
                    return Err(error("TAKE cannot return an empty array"));
                }
                let cond = match (name.as_str(), n >= 0) {
                    ("TAKE", true) => format!("__pos <= {n}"),
                    ("TAKE", false) => format!("__pos > __len + {n}"),
                    ("DROP", true) => format!("__pos > {n}"),
                    _ => format!("__pos <= __len + {n}"),
                };
                let selected = if let Some(c) = args.get(2).and_then(Option::as_ref) {
                    let count = self.integer(c)?;
                    let len = rel.columns.len();
                    let magnitude = count.unsigned_abs().min(len as u64) as usize;
                    let (start, end) = match (name.as_str(), count >= 0) {
                        ("TAKE", true) => (0, magnitude),
                        ("TAKE", false) => (len - magnitude, len),
                        ("DROP", true) => (magnitude, len),
                        _ => (0, len - magnitude),
                    };
                    if start == end {
                        return Err(error("array cannot have zero columns"));
                    }
                    rel.columns = rel.columns[start..end].to_vec();
                    rel.columns
                        .iter()
                        .map(|c| quote_ident(&c.name))
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    "* EXCLUDE (__pos,__len)".into()
                };
                format!("SELECT {selected} FROM (SELECT *, row_number() OVER () AS __pos, count(*) OVER () AS __len FROM {source}) WHERE {cond} ORDER BY __pos")
            }
            "CHOOSECOLS" => {
                arity(2, 255)?;
                let mut selected = vec![];
                let mut columns = vec![];
                for i in 1..args.len() {
                    let n = self.integer(arg(i)?)?;
                    let index = if n < 0 {
                        rel.columns.len() as i64 + n
                    } else {
                        n - 1
                    };
                    if index < 0 || index as usize >= rel.columns.len() {
                        return Err(error("CHOOSECOLS index outside array"));
                    }
                    let c = rel.columns[index as usize].clone();
                    selected.push(quote_ident(&c.name));
                    columns.push(c);
                }
                rel.columns = columns;
                format!("SELECT {} FROM {source}", selected.join(","))
            }
            "TOPN" => {
                arity(3, 4)?;
                let n = self.integer(arg(0)?)?;
                if n < 0 {
                    return Err(error("TOPN count must be nonnegative"));
                }
                let asc = match args.get(3).and_then(Option::as_ref).map(|n| &n.kind) {
                    None => false,
                    Some(NodeKind::Bool(b)) => *b,
                    _ => return Err(error("TOPN asc must be Boolean")),
                };
                format!(
                    "SELECT {selected_array} FROM {source} ORDER BY {} {} NULLS LAST LIMIT {n}",
                    self.row_expr(arg(2)?, &aligned)?,
                    if asc { "ASC" } else { "DESC" }
                )
            }
            _ => return Err(error(format!("{name} is not a table function"))),
        };
        Ok(rel)
    }
}
pub fn compile(
    node: &Node,
    catalog: &dyn Catalog,
    opts: &CompileOptions,
) -> Result<Option<Compiled>> {
    if !table_call(node) {
        return Ok(None);
    }
    let rel = Lower { catalog, opts }.relation(node)?;
    let ir = crate::Expr::new(
        crate::ExprKind::Sql(rel.sql.clone()),
        crate::ir::TypeInfo::scalar(ScalarType::Any),
    );
    Ok(Some(Compiled {
        grain: Grain::Table,
        ty: ScalarType::Any,
        expr_sql: format!("({})", rel.sql),
        query_sql: rel.sql,
        ir,
        err_sql: None,
        output_name: opts.output_name.unwrap_or("result").into(),
        fused: None,
    }))
}

/// Make a dynamic array available to the regular binder as a derived relation.
pub(crate) fn selection(
    node: &Node,
    catalog: &dyn Catalog,
    opts: &CompileOptions,
) -> Result<Option<TableInfo>> {
    let NodeKind::Call { name, .. } = &node.kind else {
        return Ok(None);
    };
    if !table_call(node) {
        return Ok(None);
    }
    if name.eq_ignore_ascii_case("PIVOTBY") {
        return Err(error(
            "a dynamic pivot schema must be evaluated as a table before selecting its columns",
        ));
    }
    let relation = Lower { catalog, opts }.relation(node)?;
    Ok(Some(TableInfo {
        sql_name: format!("({})", relation.sql),
        columns: relation.columns,
    }))
}
