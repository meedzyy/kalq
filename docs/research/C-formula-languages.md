# Research Track C: Formula languages, shared IR, cross-table and cross-file references

- **Date:** 2026-11-21
- **Status:** Research draft
- **ADR:** `docs/adr/0003-formula-language-and-ir.md` (Proposed)
- **Assumption:** the engine is DuckDB (Track B), so formulas mostly **compile to SQL**. The IR is engine-neutral; only the last lowering step emits DuckDB SQL.

This document has two parts:

- **Part A:** survey, comparison table, findings and frontend recommendation.
- **Part B:** the design of the shared expression IR, precise enough to implement in the `formula` crate. It covers types, errors, references, the function-to-SQL mapping, the EBNF grammar and the function backlog.

Every SQL example in Part B was run on DuckDB 1.4.5 (Python wheel, scratch venv) on 2026-11-21. Outputs are quoted where they matter.

---

# Part A: Survey and recommendation

## A.1 Languages surveyed

| Language | Paradigm | Expressiveness | Learnability (for our 4 personas) | Compile-to-SQL feasibility | Reusable implementation (licence) | Verdict |
|---|---|---|---|---|---|---|
| **Excel formulas** (structured refs, dynamic arrays, `LET`/`LAMBDA`/`XLOOKUP`/`FILTER`/`GROUPBY`) | Functional, cell/array-oriented, 500+ functions | High for scalar, row and aggregate logic. Dynamic arrays and `GROUPBY`/`PIVOTBY` add relational operations. `LAMBDA` makes it Turing-complete. | Highest. Hundreds of millions of users already know it. | **High** for table formulas: `*IFS` becomes `agg FILTER (WHERE …)`, lookups become joins, IF becomes CASE. Cell-grid recalculation is not SQL-shaped and goes to Track D. | `formualizer-parse` 4.2.0 (MIT OR Apache-2.0; Excel and OpenFormula dialects, structured refs, spans). `formualizer` 0.14.0 engine, 400+ functions. `IronCalc` 0.9.1 (MIT OR Apache-2.0, grid engine). `xlformula_engine` 0.1.18 (MIT OR Apache-2.0, last release 2023-05, stale). `formulajs` 4.6.1 (MIT, JS function semantics). **HyperFormula 3.5.0: GPL-3.0-only or commercial, so avoid.** | **MVP, primary** |
| **OpenFormula** (ODF 1.3 Part 4) | Standardised Excel-like grammar and semantics | Same as Excel (older function set) | Same as Excel | Same | Spec only (OASIS). `formualizer-parse` has an OpenFormula dialect. | **Use as the written spec** for grammar and semantic edge cases where Microsoft docs are vague |
| **SQL** (DuckDB dialect) | Declarative relational | Highest relational power: joins, windows, CTEs, ASOF | Medium. Coders and BI people know it; Excel users mostly don't. | **Native** (identity) | `sqlparser` 0.64.0 (Apache-2.0) for binding and dependency extraction. DuckDB executes it. | **MVP** |
| **Python expressions** (Grist-style `$Amount * 1.1`, Polars-like method chains) | Expression subset of Python | Medium as a restricted subset. Unlimited when escalated to a kernel UDF. | High for data scientists. Grist shows that non-programmers cope with `$col` formulas. | **Medium**: a whitelisted subset lowers to IR. Anything else becomes an out-of-process UDF (slow path, Track F). | `ruff_python_parser` (MIT; crates.io 0.0.23, or fork `rustpython-ruff_python_parser` 0.16.10, MIT). Grist core (Apache-2.0) as a semantic reference. | **MVP** (spec requirement; restricted subset) |
| **PRQL** | Pipeline relational language (`from t \| filter … \| derive … \| aggregate …`) | Relational and expression level, a little less than SQL | Medium-high. Pipelines read top-down. | **Native**: `prqlc` compiles to SQL and has a **`DuckDb` dialect** (`prqlc/src/sql/dialect.rs`, `Dialect::DuckDb`). | `prqlc` 0.13.14 (Apache-2.0, released 2026-07-24, repo active 2026-11-20). Depends on `sqlparser` 0.64, the same version we would use. | **Optional frontend behind a cargo feature** (cheap, about 1 day) |
| **Malloy** | Semantic-model and query language (sources, measures, dimensions, nesting) | High. Nested queries and reusable measures. | Low-medium | High (it compiles to SQL, DuckDB included) | `@malloydata/malloy` 0.0.438 (MIT), **TypeScript** compiler, so we would need a Node or JS runtime in the core | Not in MVP. Borrow the *semantic-model* ideas (named measures). |
| **DAX** | Functional, measures plus calculated columns, filter context | Very high for BI (CALCULATE, context transition, time intelligence) | Low. Filter context is notoriously hard to learn. | Low-medium. Calculated columns map well. Measures map to `GROUP BY` plus injected filters. `CALCULATE` with context transition is hard. | No OSS engine of note. The language is documented by Microsoft. | Not in MVP. Copy the **measure vs calculated column** split in the IR (see B.6). |
| **Power Query M** | Lazy functional ETL language with query folding | High for ETL | Low (power users only) | Medium. "Query folding" is itself compile-to-SQL, but only for a subset. | Spec only (Microsoft). No OSS engine. | Not in MVP. Possible later as an *import* converter. |
| **Polars expressions** | Lazy expression DSL (`col("a") * 1.1`, `.filter()`, `.over()`) | High (windows, lists, structs) | Medium (coders) | High in concept. Polars has its own planner, not SQL. | `polars-plan` 0.55.2 (MIT) | Not a separate frontend. Its method-chain style is folded into the Python-expression frontend. |
| **Grist** (Python formulas) | Per-row Python with `$col`, `Table.lookupOne()` | Full Python | High | Low natively: it runs real Python per row. Only the subset we lower is fast. | grist-core (Apache-2.0, 12.1k stars) | Semantic reference for the Python frontend (`$col`, lookups) |
| **Quadratic** (cell code: Python, JS, SQL, formulas) | Grid with code cells | Full languages in cells | High | Per cell. SQL cells pass through. | Quadratic Source Available License 2024 (non-OSI; ScanCode lists it as non-commercial). A blog post says it went closed-source in March 2026; not verified. | Product inspiration only. **Don't reuse code.** |

## A.2 Key findings

1. **Excel table formulas are SQL in disguise.** `SUMIFS(T[x], T[c], "YES")` is `SELECT SUM(x) FROM T WHERE c ILIKE 'yes'`. `XLOOKUP` is a `LEFT JOIN` that keeps the first match. Approximate `VLOOKUP`/`XLOOKUP` (match mode -1 or 1) is DuckDB's **`ASOF LEFT JOIN`**. `SUMIFS` inside a calculated column that is keyed on `[@Col]` is a **window** (`SUM() OVER (PARTITION BY …)`) or a **pre-aggregated join**. `FILTER`/`SORT`/`UNIQUE`/`GROUPBY`/`PIVOTBY` are relational operators. So a vectorised, speed-first design compiles Excel syntax to set-based SQL. It does not evaluate row by row.
2. **What does not map directly is Excel's value semantics.** Each of these needs an explicit rule in the compiler:
   - Text comparison is case-insensitive.
   - Blank counts as 0 in arithmetic and as `""` in text.
   - Errors are values that propagate.
   - `"<>YES"` matches blanks, but SQL `NULL <> 'YES'` is NULL, so it does not.
   - Wildcards use `* ? ~`.
   - `MOD` takes the sign of the divisor. DuckDB `-5 % 3 = -2`; Excel `MOD(-5,3) = 1`.
   - `ROUND` is decimal-correct. **DuckDB `round(1.005::DOUBLE, 2) = 1.0`, Excel gives `1.01`.** Measured: casting to `DECIMAL(38,12)` first gives 1.01, 0.29 and 8.35, matching Excel.
   - **Division by zero gives `inf` in DuckDB 1.4.5** (measured `SELECT 1/0 → inf`). Excel gives `#DIV/0!`.
   - `ln(0)` and `sqrt(-1)` *raise* query errors in DuckDB (measured). Excel gives `#NUM!`.
   Each rule becomes a lowering rule or a small SQL macro (B.8).
3. **We can reuse an Excel parser with a compatible licence.** `formualizer-parse` (MIT OR Apache-2.0, 4.2.0, updated 2026-11-08) already tokenises Excel and OpenFormula. It parses structured references (`#All`, `#Data`, `#Headers`, `#Totals`, `#This Row`, `@`) with source spans and resource limits. Its engine (`formualizer`, 400+ functions, Arrow-backed) can also serve as a **conformance oracle** for scalar semantics and as a candidate cell-level evaluator for Track D. **HyperFormula is GPL-3.0-only unless you buy a licence.** It can't be a dependency of an Apache-2.0 project that wants permissive redistribution, and we should not port its code.
4. **PRQL is a cheap extra frontend, with a caveat.** `prqlc` is Apache-2.0, pure Rust, has a DuckDB dialect and is maintained (0.13.14, July 2026). Integration means calling `prqlc::compile(src, Options{ target: Target::Sql(Some(Dialect::DuckDb)) })` and treating the output as the SQL frontend. **Caveat:** PRQL is a *relational* (pipeline) language, not a scalar-expression language, so it plugs into the IR's relational layer (`RelExpr::Sql`), not into calculated-column expressions. Release cadence has slowed (no release from July to November 2026), so keep it optional behind a cargo feature.
5. **The reference syntax can stay 100% Excel-consistent.** Excel writes a workbook-scoped name in another workbook as `Budget.xlsx!Sales`, and `'…'` quoting is needed when the name has spaces or non-alphabetic characters ([Microsoft: external references](https://support.microsoft.com/en-us/office/create-an-external-reference-link-to-a-cell-range-in-another-workbook-c98d1803-dd75-4668-ac6a-d7cca2a9b95f)). Tables are workbook-scoped names, so a table in another file is `'sales.parquet'!Orders[Amount]`. The bracket form `[Budget.xlsx]Sheet!A1` is Excel's syntax for *sheet* cell references. As a primary form it clashes with structured-reference brackets: `[sales.parquet]Orders[Amount]` starts like the host-column reference `[Col]`. We accept it on input and canonicalise it (B.4).
6. **DAX's split between measures and calculated columns is the right mental model** for a BI tool, and maps cleanly onto IR *grain*:
   - Calculated column = `Row(table)` grain, which becomes a projected column.
   - Measure = `Scalar` aggregate. A visual's group-by and filters are *injected* at plan time and become `GROUP BY` plus `WHERE`.
   We take this model but not the DAX syntax.
7. **Errors in a columnar engine:** a value-plus-error-code side column, emitted *only* when static analysis says an expression may error, costs nothing on the common path (base data never contains errors). It still reproduces Excel's "first error wins" propagation with `coalesce(e1, e2, …)`.

## A.3 Decision method

**Criteria and weights:**

| Criterion | Weight |
|---|---|
| Persona reach | 25 |
| Compile-to-SQL feasibility | 25 |
| Implementation cost (higher score = cheaper) | 20 |
| Licence of reusable implementation (Apache-2.0 compatible; also a gate) | 15 |
| Learnability | 15 |

Scores are 1–5 judgements from A.1. They are not measured; there is no runtime benchmark for "language choice". Formula *execution* benchmarks belong to Track D. Normalised score = Σ wᵢ·(sᵢ−1)/4 / Σw × 100.

| Frontend | Reach | SQL | Cost | Licence | Learn | **Score** | Rank range under ±30% on each weight |
|---|---|---|---|---|---|---|---|
| SQL (DuckDB) | 4 | 5 | 5 | 5 | 3 | **86.2** | 1–2 |
| Excel | 5 | 4 | 3 | 5 | 5 | **83.8** | 1–2 |
| PRQL | 2 | 5 | 5 | 5 | 3 | **73.8** | 3 |
| Python-expr | 4 | 3 | 3 | 5 | 4 | **67.5** | 4 |
| Polars-expr | 3 | 3 | 3 | 5 | 3 | 57.5 | 5 |
| Malloy | 2 | 4 | 2 | 5 | 2 | 48.8 | 6 |
| DAX | 4 | 2 | 1 | 3 | 2 | 36.2 | 7 |
| Power Query M | 3 | 2 | 1 | 3 | 2 | 30.0 | 8 |

- **Pareto frontier (reach vs cost):** Excel (highest reach), SQL (highest reach-to-cost ratio) and PRQL (cheap).
- **Robustness:** the ranking is stable under ±30% weight changes. Excel and SQL swap places; nothing else moves.
- **Python-expr** ranks 4th but is kept for the MVP because the spec requires it for the data-science persona. It is restricted to a subset that lowers to IR.

## A.4 Recommendation

1. **MVP frontends:**
   - **Excel syntax** (primary; parser reused from `formualizer-parse`, binder and lowering ours).
   - **SQL** (DuckDB dialect, passed through after binding with `sqlparser`).
   - **Python expression** (restricted subset via `ruff_python_parser`, Grist-style `$col`).
2. **Optional:** **PRQL** behind `--features prql`, via the `prqlc` crate targeting `Dialect::DuckDb` and plugged in at the relational layer. Verified: Apache-2.0, DuckDB dialect present, active repository.
3. **Not in MVP:** Malloy (TypeScript runtime), DAX and M (no OSS implementation, high cost). Take DAX's measure/column semantics into the IR.
4. **Formula language is a per-project default with a per-formula override.** The project setting is `formula.default_syntax: excel|sql|python|prql`. A formula can override it with a prefix: `=` means Excel, `sql:`, `py:`, `prql:`. Every syntax lowers to the same IR (B.2) and **round-trips to Excel syntax** for display where it can, so users can switch views.
5. **Conformance:**
   - Use the formualizer engine, formulajs and real Excel outputs as oracles. Test cases come from the spec's formula conformance suite.
   - Run property tests that evaluate IR → DuckDB SQL against a reference interpreter of the IR on random data.

---

# Part B: Shared expression IR design

## B.1 Pipeline

```
 source text ──► frontend parser ──► surface AST ──► binder ──────────► typed IR ──► optimiser ──► lowering ──► DuckDB SQL
 (excel|sql|py|prql)  (formualizer-parse  (per language)  (catalog lookup,     (Expr/RelExpr,  (const fold,   (sql_gen.rs)
                       / sqlparser /                      names → ids,         grain, types,   decorrelate,
                       ruff / prqlc)                      coercions, errors)   may_error)      CSE, batching)
```

- **Frontends** produce surface ASTs and share nothing.
- **The binder** is shared. It resolves names through the catalog (B.4), assigns types and grain (B.3), inserts coercions and computes `may_error`.
- **The optimiser** does the speed-critical rewrites (B.6):
  - Batch aggregates on the same table into one scan.
  - Decorrelate `*IFS` and lookups in calculated columns into windows or joins.
  - Constant-fold criteria and `DATE()`.
  - Drop `COALESCE` and error columns when catalog statistics prove a column has no NULLs.
- **Lowering** is the only engine-specific code (`lower_duckdb.rs`). A Polars or DataFusion lowering could be added later without touching frontends.

## B.2 IR definitions (Rust)

```rust
// crates/formula/src/ir.rs
use smallvec::SmallVec;

pub type Span = std::ops::Range<u32>;          // byte offsets into the source text
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub struct TableId(pub u32);   // catalog ids
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub struct ColumnId { pub table: TableId, pub col: u32 }
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub struct VarId(pub u32);     // LET / LAMBDA variables
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub struct ParamId(pub u32);   // named scalar inputs (what-if cells)
#[derive(Clone, Copy, PartialEq, Eq, Hash)] pub struct FuncId(pub u16);    // index into the function registry

/// A typed IR node. `ty` is filled in by the binder; frontends never build Expr directly.
pub struct Expr {
    pub kind: ExprKind,
    pub ty: TypeInfo,
    pub span: Span,
}

pub enum ExprKind {
    // ---- leaves ----
    Literal(Literal),
    /// A column value in a row context. `ctx` says which row scope it reads (B.6).
    Col { col: ColumnId, ctx: RowCtx },
    /// Whole column as a range argument, e.g. Table1[Money Amount] passed to SUM/SUMIFS.
    /// Only legal as an argument of Aggregate/Lookup or as a spill (grain Row(table)).
    Range { col: ColumnId },
    Param(ParamId),
    Var(VarId),
    /// Literal error or a bind-time error (#REF!, #NAME?) kept in the tree so the formula still renders.
    Error { code: ErrorCode, message: Option<Box<str>> },

    // ---- scalar operators ----
    Unary  { op: UnaryOp, arg: Box<Expr> },
    Binary { op: BinaryOp, lhs: Box<Expr>, rhs: Box<Expr> },
    /// Built-in row-wise scalar function (ROUND, LEFT, DATE, TEXT, ...). Argument count/types checked by registry.
    Call   { func: FuncId, args: Vec<Expr> },
    /// IF / IFS / SWITCH. `otherwise = None` means #N/A for IFS and FALSE for 2-arg IF.
    Cond   { branches: SmallVec<[(Expr, Expr); 2]>, otherwise: Option<Box<Expr>> },
    /// Coercion inserted by binder (never written by users). mode decides error-vs-null on failure.
    Cast   { arg: Box<Expr>, to: ScalarType, mode: CastMode },
    /// IFERROR (mask = ALL) / IFNA (mask = {NA}).
    Catch  { arg: Box<Expr>, mask: ErrorMask, fallback: Box<Expr> },
    Let    { bindings: Vec<(VarId, Expr)>, body: Box<Expr> },
    Lambda { params: Vec<VarId>, body: Box<Expr> },             // P1: LAMBDA, MAP, BYROW, REDUCE
    Apply  { lambda: Box<Expr>, args: Vec<Expr> },

    // ---- set-based operators (the reason the IR exists) ----
    Aggregate(Box<Aggregate>),
    Lookup(Box<Lookup>),
    Window(Box<Window>),
    /// Table-valued expression (FILTER, SORT, UNIQUE, GROUPBY, PIVOTBY, SQL/PRQL subquery).
    Rel(Box<RelExpr>),
    /// Escape hatch: WASM plugin function or kernel (Python/R) UDF. Executed via DuckDB UDF/Arrow.
    Udf { name: Box<str>, provider: UdfProvider, args: Vec<Expr> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowCtx {
    /// The row currently being evaluated in the innermost row scope.
    /// In a calculated column of table T: a row of T. Inside an Aggregate over U: a row of U.
    Current,
    /// A row from an enclosing scope. Outer(1) inside SUMIFS-in-a-calc-column is the host row ([@Col]).
    /// Its presence makes the Aggregate/Lookup *correlated* (B.6).
    Outer(u8),
}

pub enum Literal { Number(f64), Int(i64), Decimal(i128, u8 /*scale*/), Text(Box<str>), Bool(bool),
                   Date(i32 /*days since 1970-01-01*/), DateTime(i64 /*µs*/), Blank,
                   Array { rows: u32, cols: u32, items: Vec<Literal> } }   // {1,2;3,4}

pub enum UnaryOp  { Neg, Plus, Percent /* x% = x/100 */, Not }
pub enum BinaryOp { Add, Sub, Mul, Div, Pow, Concat /* & */,
                    Eq, Ne, Lt, Le, Gt, Ge,   // Excel semantics: text case-insensitive, cross-type ordering
                    And, Or }                 // only produced by Python/SQL frontends; Excel uses AND()/OR() calls

pub struct Aggregate {
    pub func: AggFunc,
    pub over: TableId,               // the table whose rows are aggregated (inner row scope)
    pub arg: Option<Expr>,           // evaluated with RowCtx::Current = row of `over`; None for COUNT(*)
    pub filter: Vec<Predicate>,      // ANDed; from *IFS criteria pairs or FILTER/WHERE
    pub distinct: bool,
    pub empty: EmptyResult,          // what an empty set yields: Zero (SUM/COUNT), Error(Div0) (AVERAGEIFS), Zero for MAXIFS/MINIFS
}
pub enum AggFunc { Sum, Count, CountA, CountBlank, Avg, Min, Max, Product, Median, StdevS, StdevP,
                   VarS, VarP, Mode, PercentileInc(Box<Expr>), First /*arg_min by row order*/, Last,
                   StringAgg { sep: Box<Expr>, ignore_empty: bool } /* TEXTJOIN over a range */ }
pub enum EmptyResult { Zero, Blank, Error(ErrorCode) }

pub enum Predicate {
    /// Excel criteria pair: criteria_range + criteria. `subject` is evaluated in the inner row scope.
    Criteria { subject: Expr, crit: Criteria },
    /// Arbitrary boolean (FILTER include-array, Python/SQL WHERE). TRUE keeps the row; FALSE/NULL/error drop it.
    Bool(Expr),
}

/// Parsed form of a criteria argument such as ">=10", "<>YES", "A*", 5, [@Customer], ">="&DATE(2026,1,1).
pub enum Criteria {
    Cmp { op: CmpOp, rhs: CritOperand },
    Blank,        // ""  or "="   → cell is empty
    NonBlank,     // "<>"         → cell is not empty
    /// Criteria only known at run time (e.g. criteria text stored in a column) → runtime macro xl_crit_match().
    Dynamic(Expr),
}
pub enum CmpOp { Eq, Ne, Lt, Le, Gt, Ge }
pub enum CritOperand {
    Number(Expr),                       // numeric (also dates/bools, after coercion); may be correlated
    Text(Expr),                         // exact, case-insensitive
    Pattern { like: Box<str> },         // contains unescaped * or ? → ILIKE pattern, already translated
}

pub struct Lookup {
    pub key: Expr,                      // lookup_value; usually Col{ctx: Outer(1)} in a calc column
    pub table: TableId,
    pub key_col: ColumnId,              // lookup_array
    pub ret: Vec<ColumnId>,             // return_array (several columns → spill)
    pub mode: MatchMode,
    pub search: SearchMode,             // FirstToLast | LastToFirst  (binary modes treated as these)
    pub if_not_found: Option<Box<Expr>>,// None → #N/A
}
pub enum MatchMode { Exact, ExactOrNextSmaller, ExactOrNextLarger, Wildcard }
pub enum SearchMode { FirstToLast, LastToFirst }

pub struct Window {
    pub func: WinFunc,                  // Sum/Avg/Count/Min/Max/RowNumber/Rank/Lag/Lead/...
    pub arg: Option<Expr>,
    pub partition_by: Vec<Expr>,
    pub order_by: Vec<(Expr, SortDir)>,
    pub frame: Option<Frame>,           // ROWS/RANGE BETWEEN ... ; running totals
}

/// Relational layer: used by table sheets, FILTER/SORT/UNIQUE/GROUPBY, SQL and PRQL frontends.
pub enum RelExpr {
    Scan(TableId),
    Filter    { input: Box<RelExpr>, pred: Expr },
    Project   { input: Box<RelExpr>, keep_input: bool, cols: Vec<(Box<str>, Expr)> },  // calc columns
    Aggregate { input: Box<RelExpr>, keys: Vec<(Box<str>, Expr)>, aggs: Vec<(Box<str>, Aggregate)> },
    Join      { left: Box<RelExpr>, right: Box<RelExpr>, kind: JoinKind, on: Expr },     // Inner/Left/Asof
    Sort      { input: Box<RelExpr>, keys: Vec<(Expr, SortDir)> },
    Distinct  { input: Box<RelExpr>, case_insensitive: bool },                           // UNIQUE
    Limit     { input: Box<RelExpr>, offset: i64, count: Option<i64> },                  // TAKE/DROP
    Pivot     { input: Box<RelExpr>, rows: Vec<Expr>, cols: Vec<Expr>, agg: Aggregate },   // PIVOTBY
    /// SQL/PRQL text already bound: dependency list extracted with sqlparser for the DAG.
    Sql       { text: Box<str>, deps: Vec<TableId>, schema: Schema },
}
```

### Namespaces (unresolved, as produced by frontends)

```rust
pub struct SourceRef {           // the part before '!'
    pub raw: Box<str>,           // as written: "sales.parquet", "data/2026/sales.parquet", "@finance"
    pub kind: SourceKind,
}
pub enum SourceKind {
    Alias,       // declared in project.yaml `sources:`         e.g. 'crm'!Customers
    Path,        // relative to project root (or absolute) file  e.g. 'data/sales.parquet'!Orders
    Project,     // other project, '@name' prefix (P1)           e.g. '@finance/budget.xlsx'!Plan
}
pub struct TableRefAst  { pub source: Option<SourceRef>, pub table: Box<str> }        // None = this project
pub enum ColumnSpec     { Col(Box<str>), Range(Box<str>, Box<str>) /* [[A]:[B]] */ }
pub enum ItemSpec       { Data /*default*/, All, Headers, Totals, ThisRow }
pub struct StructRefAst { pub table: Option<TableRefAst> /* None = host table */,
                          pub item: ItemSpec, pub cols: Option<ColumnSpec>, pub span: Span }
```

The binder resolves `StructRefAst` to `ExprKind::Col{ctx}`, `ExprKind::Range`, or `RelExpr::Scan`, using `TableId`s from the catalog. Each catalog entry knows its DuckDB relation name, row-order column and statistics.

## B.3 Type system

```rust
pub enum ScalarType {
    Number(NumRepr),   // one semantic type, like Excel; the physical repr is kept for speed and precision
    Text, Bool,
    Date, DateTime, Time, Duration,
    Blank,             // the type of the literal blank / empty arg
    Any,               // unknown (Dynamic criteria, Python UDF without annotation)
}
pub enum NumRepr { I64, F64, Decimal { p: u8, s: u8 } }

pub enum Grain {
    Scalar,            // one value (notebook cell, measure, scalar formula)
    Row(TableId),      // one value per row of the table → calculated column / spill
    Table,             // relational (RelExpr)
}

pub struct TypeInfo {
    pub scalar: ScalarType,
    pub nullable: bool,         // can be Blank (from catalog stats: null_count > 0)
    pub may_error: ErrorMask,   // bitset of ErrorCode the expression can produce at run time
    pub grain: Grain,
}

#[repr(u8)]
pub enum ErrorCode {            // numbering = Excel ERROR.TYPE for 1..=8
    Null = 1, Div0 = 2, Value = 3, Ref = 4, Name = 5, Num = 6, NA = 7, GettingData = 8,
    Spill = 9, Calc = 10,       // our numbering; Excel's ERROR.TYPE doc only lists 1..=8
}
pub struct ErrorMask(pub u16);  // bit n = ErrorCode n
```

Excel's ERROR.TYPE codes 1–8 come from [Microsoft's ERROR.TYPE page](https://support.microsoft.com/en-us/office/error-type-function-10958677-7c8d-44f7-ae77-b9a9ee6eefaa).

**Where each error comes from:**

| Error | When raised |
|---|---|
| `#REF!` | Bind time: unknown table, column or file, or a deleted reference. Also for a circular calculated-column dependency (the message gives the cycle path). |
| `#NAME?` | Bind time: unknown function or name. |
| `#VALUE!` | Run time: failed coercion (text that isn't a number used in arithmetic), wrong argument shape. Bind time: grain mismatch, such as a whole column used where a scalar is required. |
| `#DIV/0!` | Run time: divisor is 0 or blank, or `AVERAGEIFS` over an empty set. |
| `#N/A` | Run time: lookup not found, or `IFS` with no branch true. |
| `#NUM!` | Run time: `SQRT` of a negative, `LN` of a value ≤ 0, IRR not converging, overflow. |
| `#SPILL!` | Bind time: a `Row(T)` or `Table` result placed in a scalar slot. |
| `#CALC!` | Run time: `FILTER` returns no rows and has no `if_empty` argument. |

**Coercion rules (Excel mode).** The binder inserts `Cast`; when the types are known statically, the rule is resolved at compile time.

| Context | Number | Text | Bool | Blank | Date |
|---|---|---|---|---|---|
| Arithmetic `+ - * / ^` | as is | `TRY_CAST(x AS DOUBLE)`; NULL from a non-null input → `#VALUE!` | TRUE=1, FALSE=0 | **0** | serial days (`date - DATE '1899-12-30'`) |
| Concatenation `&` | shortest round-trip text (15 significant digits) | as is | `"TRUE"`/`"FALSE"` | `""` | serial number as text (Excel behaviour) |
| Condition (IF, AND) | ≠0 → TRUE | `"TRUE"`/`"FALSE"` (case-insensitive), else `#VALUE!` | as is | FALSE | ≠0 |
| Comparison `= <>` | numeric | **case-insensitive** (`lower(a) = lower(b)`) | as is | equals `0`, `""` and FALSE | numeric |
| Comparison `< >` across types | — | Excel order: Number < Text < Bool | — | — | — |
| Aggregates (SUM, AVERAGE over a range) | included | **ignored** (not coerced) | ignored in ranges | ignored | included |

**Documented deviation:** a bare reference to a blank (`=[@Amount]`) stays Blank (SQL NULL) and displays as empty. Excel displays 0. Arithmetic on it still yields 0, as in Excel.

**Typed columns make most of this free.** Columns from Parquet, DuckDB or typed CSV have static types. If `Amount` is `DOUBLE` with `null_count = 0` in catalog statistics, then `[@Amount]*1.1` lowers to `"Amount" * 1.1` with no `COALESCE`, no cast and no error column.

**Error representation at run time.** For every output whose `may_error ≠ ∅`, lowering emits two columns:

- the value column, which is NULL when there is an error;
- a sibling column `"<name>$err" UTINYINT`, NULL when there is no error.

Propagation is `coalesce(err(a), err(b), <local check>)`: the leftmost error wins, matching Excel's evaluation order. `Catch` (IFERROR) becomes `CASE WHEN err IS NOT NULL THEN fallback ELSE value END`, and the error column is dropped. In `--json` output the CLI renders this pair as `{"error":"#DIV/0!","message":…}`. An output with `may_error = ∅`, the common case, has no extra column and no extra cost.

## B.4 Reference and namespace grammar (chosen)

**Canonical form:** `'<file-or-alias>'!Table[Column]`. This is Excel's syntax for a workbook-scoped name in another workbook (`Budget.xlsx!Sales`), applied to tables.

| Form | Meaning | Grain / IR |
|---|---|---|
| `[@Amount]`, `[@[Money Amount]]` | Current row of the **host table** (calculated column) | `Col{ctx: Current}` in the host table, or `Outer(1)` inside an aggregate |
| `Orders[@Amount]` | Same, written explicitly. Legal only when `Orders` is the host table; otherwise `#VALUE!`. | as above |
| `[Amount]` | Whole column of the host table (Excel semantics) | `Range` |
| `Table1[Money Amount]` | Whole column of a table in this project | `Range` (argument) / `Row(Table1)` (spill) |
| `Table1[[Region]:[Amount]]` | Adjacent column range | `Rel(Project)` |
| `Table1`, `Table1[#Data]`, `Table1[#All]`, `Table1[#Headers]`, `Table1[#Totals]` | Whole table and its parts | `Rel(Scan)` |
| `sales.parquet!Orders[Amount]` | Table `Orders` in file `sales.parquet`. Quotes are optional when the file name contains only letters, digits, `_`, `.` and `-`. | `Range` |
| `'Q3 sales.xlsx'!Orders[Amount]`, `'data/2026/sales.parquet'!Orders[Amount]` | Quoted when the name has spaces, `/` or other characters; `''` escapes a quote | `Range` |
| `crm!Customers[Region]` | Source **alias** declared in `project.yaml` (`sources: { crm: { path: ../crm/crm.xlsx } }`) | `Range` |
| `sales.csv!sales[Amount]` | A single-table file (CSV, Parquet, JSON) exposes one table named after the sanitised **file stem** | `Range` |
| `'crm.xlsx'!Customers[ID]` | In xlsx files, a ListObject table name. Otherwise a sheet with a header row, with the sheet name sanitised to an identifier (`Q1 Data` → `Q1_Data`). | `Range` |
| `[sales.parquet]Orders[Amount]` | **Accepted alias** (Excel bracket-workbook style), canonicalised to `sales.parquet!Orders[Amount]` | — |
| `'@finance/budget.xlsx'!Plan[Amount]` | Another project (P1) | `Range` |

**Why this form:**

1. **It is exactly Excel's rule for workbook-scoped names.** Excel tables are workbook-scoped names, so Excel users already read `Book.xlsx!Name` as "a name from another file".
2. **It is unambiguous for the lexer.** A leading `[` always starts a host-table structured reference (`[@x]`, `[x]`). The bracket form `[sales.parquet]Orders[...]` would need lookahead to tell it apart from `[Col]`. We still accept it, because `[…]` immediately followed by an identifier is otherwise invalid, but the canonical printer never emits it.
3. **It extends naturally to paths and aliases** through quoting.
4. **It maps 1:1 onto SQL:** the catalog registers each file as a DuckDB schema (`CREATE SCHEMA "sales.parquet"` plus views over `read_parquet(…, file_row_number = true)`; `ATTACH` for `.duckdb`/`.sqlite`). So `sales.parquet!Orders[Amount]` lowers to `"sales.parquet"."Orders"."Amount"`. Verified on DuckDB 1.4.5.

**Cross-file binding rules:**

- File references are resolved relative to the project root.
- The catalog records the content hash for the reproducible-bundle manifest.
- A missing file binds to `#REF!` with message `source 'sales.parquet' not found`. A missing table gives `#REF!` with message `table 'Orders' not in 'sales.parquet' (have: …)`.
- Remote and slow sources go through the Parquet cache (spec §4.1).

**Row order.** Every catalog table exposes a hidden, stable `__row` column. For DuckDB tables this is `rowid`; for Parquet it is `file_row_number` (verified); CSV and xlsx files are materialised into the cache on import. "First match" semantics (XLOOKUP, MATCH, the `First` aggregate) and display order both depend on `__row`.

**Same syntax in other frontends:**

| Frontend | Column of another table | Current row | Other file |
|---|---|---|---|
| SQL | `"Table1"."Money Amount"` | (projection) | `"sales.parquet"."Orders"` |
| Python | `Table1["Money Amount"]` or `Table1.Amount` | `$Amount` (Grist) or `row["Money Amount"]` | `src("sales.parquet").Orders.Amount` |
| PRQL | `from Table1 \| select {`Money Amount`}` | n/a | `from `sales.parquet`.Orders` |

## B.5 How the key functions map to IR and then DuckDB SQL

Test tables (all examples were run): `Table1("Money Amount" DOUBLE, "Category 1" VARCHAR, "Name" VARCHAR, "Date" DATE)`, `Orders(OrderID, CustomerID, Amount, Qty, Date)`, `"crm.xlsx"."Customers"(ID, Region)`, `Rates(MinAmt, Rate)`.

### B.5.1 The owner's example

```
=SUMIFS(Table1[Money Amount], Table1[Category 1], "YES")
```
IR:
```
Aggregate { func: Sum, over: Table1, arg: Some(Col{Table1."Money Amount", Current}),
            filter: [Criteria{ subject: Col{Table1."Category 1", Current},
                               crit: Cmp{ Eq, Text(Literal "YES") } }],
            empty: Zero }          grain: Scalar, may_error: ∅
```
SQL:
```sql
SELECT COALESCE(SUM(t."Money Amount") FILTER (WHERE lower(t."Category 1") = 'yes'), 0) AS "result"
FROM "Table1" AS t;
-- test data: (10,'YES'),(5,'yes'),(7,'NO'),(NULL,'YES'),(3,NULL)  →  15.0  (case-insensitive, NULL amount ignored)
```

- The `FILTER (WHERE …)` form is canonical, not `WHERE`, so the optimiser can **batch every aggregate over the same table into one scan**. A dashboard with 40 `SUMIFS` on `Table1` runs as one `SELECT` with 40 filtered aggregates.
- `lower('YES')` is constant-folded to `'yes'`.

### B.5.2 Criteria strings

`Criteria::parse(arg)` runs at bind time when the argument is constant, or is a constant prefix `&` an expression. The steps:

1. Strip the operator prefix (`>=`, `<=`, `<>`, `=`, `>`, `<`).
2. If the remainder is empty: `=` or `""` means `Blank`; `<>` means `NonBlank`.
3. If the remainder parses as a number, date, `TRUE` or `FALSE` (locale-aware): `CritOperand::Number`.
4. Else if it contains an unescaped `*` or `?` and the op is `=`/`<>`: `Pattern`, translated as:
   - `*` → `%` and `?` → `_`;
   - `~*` → `*`, `~?` → `?` and `~~` → `~`;
   - existing `%`, `_` and `\` are escaped with `\`;
   - lowered with `ESCAPE '\'`.
5. Else: `Text`.

Truth table (subject `s`, typed VARCHAR unless noted):

| Criteria | IR | DuckDB predicate | Notes |
|---|---|---|---|
| `"YES"` | `Cmp(Eq, Text)` | `lower(s) = 'yes'` | case-insensitive |
| `"<>YES"` | `Cmp(Ne, Text)` | `lower(s) IS DISTINCT FROM 'yes'` | **blanks match**, as in Excel (measured: counts the `NO` row and the NULL row) |
| `"A*"` | `Pattern("a%")` | `coalesce(s ILIKE 'a%' ESCAPE '\', false)` | `Apple`, `avocado`, `A_b%` → 3 |
| `"A_b*"` | `Pattern("a\_b%")` | `coalesce(s ILIKE 'a\_b%' ESCAPE '\', false)` | SQL metacharacters `_ %` in the criterion are escaped; only `*`/`?` are wildcards |
| `"~*"` | `Text("*")` | `lower(s) = '*'` | tilde-escaped wildcard becomes a literal |
| `"<>A*"` | `Cmp(Ne, Pattern)` | `NOT coalesce(s ILIKE 'a%' ESCAPE '\', false)` | |
| `">=10"` on DOUBLE `n` | `Cmp(Ge, Number(10))` | `n >= 10` | NULL is excluded, as in Excel |
| `">=10"` on VARCHAR | `Cmp(Ge, Number)` | `TRY_CAST(s AS DOUBLE) >= 10` | Excel matches numeric-looking text in `*IF` criteria |
| `">="&DATE(2026,1,1)` on DATE `d` | `Cmp(Ge, Number(Date))` | `d >= DATE '2026-01-01'` | prefix parsed statically; no string round-trip |
| `"="` / `""` | `Blank` | `(s IS NULL OR s = '')` | numeric column: `n IS NULL` |
| `"<>"` | `NonBlank` | `(s IS NOT NULL AND s <> '')` | |
| `"YES"` on DOUBLE column | constant FALSE | the aggregate folds to its empty value (`0`) | no scan at all |
| `D2` (criteria text from data) | `Dynamic` | `xl_crit_match(s, crit)` macro (B.8) | slow path |

### B.5.3 COUNTIFS / AVERAGEIFS / MAXIFS (batched in one scan)

```
=COUNTIFS(Table1[Money Amount], ">=10")      =COUNTIFS(Table1[Category 1], "<>YES")
=COUNTIFS(Table1[Name], "A*")                 =AVERAGEIFS(Table1[Money Amount], Table1[Date], ">="&DATE(2026,1,1))
```
```sql
SELECT count(*) FILTER (WHERE t."Money Amount" >= 10)                               AS f1,  -- 1
       count(*) FILTER (WHERE lower(t."Category 1") IS DISTINCT FROM 'yes')        AS f2,  -- 2
       count(*) FILTER (WHERE coalesce(t."Name" ILIKE 'a%' ESCAPE '\', false))      AS f3,  -- 3
       avg(t."Money Amount") FILTER (WHERE t."Date" >= DATE '2026-01-01')           AS f4,  -- 8.5
       count(t."Money Amount") FILTER (WHERE t."Date" >= DATE '2026-01-01')         AS f4$n -- for #DIV/0!
FROM "Table1" AS t;
```

- `AVERAGEIFS` has `empty: Error(Div0)`. Lowering adds `f4$err = CASE WHEN f4$n = 0 THEN 2 END`.
- `MAXIFS` and `MINIFS` use `empty: Zero` (Excel returns 0): `COALESCE(max(x) FILTER (…), 0)`.

### B.5.4 Row-level calculated columns vs scalar/aggregate formulas

The binder assigns grain and the placement determines the role:

| Formula placed in… | Required grain | Example | SQL shape |
|---|---|---|---|
| Table-sheet calculated column of `T` | `Row(T)` (or `Scalar`, broadcast) | `=[@Amount]*1.1` | one projected column in `SELECT t.*, … FROM T` |
| Notebook formula cell or named measure | `Scalar` | `=SUMIFS(...)` | `SELECT agg … FROM T` (one row) |
| Visual / pivot value (measure) | `Scalar`, evaluated **per group** | `Total := SUM(Orders[Amount])` | the visual injects `GROUP BY` keys plus filters (DAX-style filter context) |
| Spill / `FILTER` result | `Table` | `=FILTER(Table1, Table1[Category 1]="YES")` | `SELECT … WHERE … ORDER BY __row` |

The binder checks four rules:

- `Row(T)` combined with `Row(T)` gives `Row(T)`.
- `Row(T)` combined with `Scalar` gives `Row(T)` (broadcast).
- `Row(T)` combined with `Row(U)` where T ≠ U is `#VALUE!`, with the hint "use XLOOKUP or SUMIFS to bring values from U into T".
- `Range` outside an aggregate or lookup in a scalar slot is `#SPILL!`.

All calculated columns of one table sheet compile into **one** `SELECT`, in topological order. DuckDB's lateral column aliases (verified: `SELECT 10 AS x, x*2 AS y`) let a later column reference an earlier one without nesting.

**`=[@Amount]*1.1`** (Amount is nullable DOUBLE):
```sql
SELECT o.*, (coalesce(o."Amount", 0) * 1.1) AS "Gross" FROM "Orders" AS o ORDER BY o.rowid;
-- NULL Amount → 0.0 (Excel blank-as-zero). If stats show null_count = 0: (o."Amount" * 1.1)
```

**`=[@Amount]/[@Qty]`** (may error with `#DIV/0!`):
```sql
SELECT o.*,
  CASE WHEN coalesce(o."Qty", 0) = 0 THEN NULL ELSE coalesce(o."Amount", 0) / o."Qty" END AS "Unit Price",
  CASE WHEN coalesce(o."Qty", 0) = 0 THEN 2 END::UTINYINT                                 AS "Unit Price$err"
FROM "Orders" AS o;
-- (100,4)→25.0,NULL  (50,0)→NULL,2  (20,NULL)→NULL,2  (NULL,2)→0.0,NULL
```
The guard is required: bare DuckDB `1/0` returns `inf`.

**`=IFERROR([@Amount]/[@Qty], 0)`:** the `Catch` node removes the error column:
```sql
CASE WHEN coalesce(o."Qty", 0) = 0 THEN 0 ELSE coalesce(o."Amount", 0) / o."Qty" END AS "Unit Price"
```

### B.5.5 Correlated aggregates: SUMIFS inside a calculated column

The optimiser decorrelates by criteria shape:

| Criteria shape | Rewrite |
|---|---|
| Only constants | evaluate once (scalar subquery), broadcast |
| Equality to `[@Col]` of the host, aggregating **the same table** | **window** `agg() OVER (PARTITION BY key)` |
| Equality to `[@Col]`, **another table** | **pre-aggregate + LEFT JOIN** on key |
| Inequality to `[@Col]`, same table, orderable (running total) | window with frame `ORDER BY … ROWS UNBOUNDED PRECEDING` |
| Anything else | leave as a correlated subquery; DuckDB decorrelates it internally |

Same table, `=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID])`:
```sql
SELECT o.*, sum(o."Amount") OVER (PARTITION BY lower(o."CustomerID")) AS "CustTotal" FROM "Orders" AS o;
-- 'C2' and 'c2' share a partition (Excel equality is case-insensitive)
```
SUM over an all-NULL partition yields NULL, so wrap it as `COALESCE(…, 0)` when the subject column is nullable.

Cross-file, in `crm.xlsx!Customers`: `=SUMIFS(Orders[Amount], Orders[CustomerID], [@ID], Orders[Date], ">="&DATE(2026,1,1))`:
```sql
SELECT c.*, COALESCE(a."v", 0) AS "Revenue 2026"
FROM "crm.xlsx"."Customers" AS c
LEFT JOIN (SELECT lower(o."CustomerID") AS "k", sum(o."Amount") AS "v"
           FROM "Orders" AS o
           WHERE o."Date" >= DATE '2026-01-01'
           GROUP BY 1) AS a
  ON lower(c."ID") = a."k"
ORDER BY c.rowid;
```

### B.5.6 XLOOKUP / VLOOKUP

Exact match, first match top-down, case-insensitive text, cross-file. In `Orders`: `=XLOOKUP([@CustomerID], 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region], "Unknown")`:
```sql
SELECT o.*, CASE WHEN lk."k" IS NULL THEN 'Unknown' ELSE lk."v" END AS "Region"
FROM "Orders" AS o
LEFT JOIN (SELECT lower(c."ID") AS "k", arg_min(c."Region", c.rowid) AS "v"   -- first match by row order
           FROM "crm.xlsx"."Customers" AS c GROUP BY 1) AS lk
  ON lower(o."CustomerID") = lk."k"
ORDER BY o.rowid;
-- Customers has 'C1'→North and duplicate 'c1'→DUP: result C1→North, C2→South, C9→Unknown, c2→South
```

- The pre-aggregation on the key guarantees the join never multiplies rows.
- Without `if_not_found`, the result is `NULL` plus `"Region$err" = CASE WHEN lk.k IS NULL THEN 7 END` (`#N/A`).
- `search_mode = -1` (last to first) uses `arg_max(…, rowid)`.
- Numeric keys skip `lower()`.

**Approximate match.** `VLOOKUP(x, Rates, 2, TRUE)` and `XLOOKUP(x, Rates[MinAmt], Rates[Rate], , -1)` lower to `ASOF LEFT JOIN … ON x >= key`:
```sql
SELECT o."OrderID", r."Rate" FROM "Orders" AS o
ASOF LEFT JOIN "Rates" AS r ON coalesce(o."Amount", 0) >= r."MinAmt" ORDER BY o.rowid;
-- 100→0.10, 50→0.05, 20→0.0, NULL→0.0
```
Match mode `1` (exact or next larger) uses `ON x <= key` (verified). `VLOOKUP(key, Table, n, FALSE)` is the same as XLOOKUP, with `ret` set to the n-th column of `Table`, resolved at bind time. An out-of-range `n` is a bind-time `#REF!`.

**Scalar lookup** (literal key, in a notebook cell):
```sql
SELECT CASE WHEN count(*) = 0 THEN 'Unknown' ELSE arg_min(o."Amount", o.rowid) END
FROM "Orders" AS o WHERE lower(o."CustomerID") = 'c2';
```
`count(*)` tells "not found" apart from "found a blank".

### B.5.7 IF / IFS / SWITCH

`=IFS([@Amount]>=100, "L", [@Amount]>=50, "M", TRUE, "S")` → `Cond`:
```sql
CASE WHEN o."Amount" >= 100 THEN 'L' WHEN o."Amount" >= 50 THEN 'M' ELSE 'S' END
```
- `IFS` without a final `TRUE` adds `ELSE NULL` and the error code `7` (`#N/A`).
- A blank `Amount` compares as 0 (`coalesce(o."Amount",0) >= 100`) when nullable.
- A 2-argument `IF(c, x)` gives `ELSE false`.
- `SWITCH(e, v1, r1, …, d)` becomes `CASE <e> WHEN …`. For text `e`, both sides go through `lower()`.

### B.5.8 LET

`=LET(g, [@Amount]*1.1, IF(g>50, g, 0))`:
- Inline when a variable is used once or is a cheap leaf.
- Otherwise hoist to a hidden lateral alias (verified on DuckDB):
```sql
SELECT * EXCLUDE ("__let_g") FROM (
  SELECT o.*, coalesce(o."Amount", 0) * 1.1 AS "__let_g",
         CASE WHEN "__let_g" > 50 THEN "__let_g" ELSE 0 END AS "Big"
  FROM "Orders" AS o ORDER BY o.rowid);
```

`LAMBDA` (P1) is bound by β-reduction: inline substitution into `Apply` at bind time. Recursive named LAMBDAs are rejected in vectorised mode and fall back to the Track-D cell evaluator.

### B.5.9 ROUND, MOD, TEXT, DATE

| Excel | IR | DuckDB SQL | Check |
|---|---|---|---|
| `ROUND(x, n)` | `Call(ROUND)` | `xl_round(x, n)` := `CAST(round(CAST(x AS DECIMAL(38,12)), n) AS DOUBLE)` | `1.005→1.01`, `0.285→0.29`, `-2.5→-3`, `1234.5678,-2→1200`. Plain `round(1.005::DOUBLE,2)` gives `1.0` ✗. DECIMAL/INT inputs use plain `round()`. For \|x\| ≥ 1e26 use plain `round()`. |
| `ROUNDUP` / `ROUNDDOWN` | `Call` | `sign(x)*ceil(abs(x)*10^n)/10^n` (via DECIMAL) / `trunc` | |
| `MOD(a, b)` | `Call(MOD)` | `a - b * floor(a / b)` plus `#DIV/0!` guard | DuckDB `%` has the sign of the dividend ✗ |
| `TEXT(d, "yyyy-mm-dd")` | `Call(TEXT, fmt const)` | `strftime(d, '%Y-%m-%d')` | Excel format → strftime table at bind time |
| `TEXT(x, "0.00")` | | `format('{:.2f}', x)` | `3.14` ✓ |
| `TEXT(x, "#,##0")` / `"#,##0.00"` | | `format('{:,.0f}', x)` / `format('{:,.2f}', x)` | `1,234,568` ✓ |
| `TEXT(x, "0.0%")` | | `printf('%.1f%%', x*100)` | `25.6%` ✓ |
| `TEXT` with a non-constant or unsupported format | | `xl_text(x, fmt)` UDF (Rust, uses the formualizer number formatter) | slow path, flagged |
| `DATE(y, m, d)` constants | constant-fold | `DATE '2026-01-01'` | |
| `DATE(y, m, d)` dynamic | `Call(DATE)` | `CAST(make_date(y, 1, 1) + to_months(m - 1) + to_days(d - 1) AS DATE)` | handles overflow like Excel: `DATE(2026,14,1)=2027-02-01`, `DATE(2026,3,0)=2026-02-28` ✓ |
| date → serial | `Cast(Number)` | `d - DATE '1899-12-30'` | `2026-01-01 → 46023` ✓ (Excel's fake 1900-02-29 is only relevant for serials < 61) |
| `TODAY()` / `NOW()` | `Call` (volatile) | `current_date` / `now()`, bound once per run (deterministic, injectable clock) | |

### B.5.10 FILTER, UNIQUE, GROUPBY (table-valued)

```
=FILTER(Table1, Table1[Category 1]="YES", "none")
  → SELECT * EXCLUDE (__row) FROM "Table1" WHERE lower("Category 1") = 'yes' ORDER BY __row
=GROUPBY(Orders[CustomerID], Orders[Amount], SUM)
  → SELECT min_by("CustomerID", rowid) AS "CustomerID", sum("Amount") AS "Amount"
    FROM "Orders" GROUP BY lower("CustomerID") ORDER BY 1
```

- Grouping and `UNIQUE` follow Excel's case-insensitive equality. The first-seen spelling is kept with `min_by`.
- `FILTER` with zero rows and no `if_empty` argument gives `#CALC!`.

## B.6 Optimiser rules (speed-first, in order)

1. **Constant folding:** criteria, `DATE()`, `lower('LIT')`, typed criteria contradictions (text criterion on a numeric column → empty-set value).
2. **Null and error elision:** if catalog statistics say `null_count = 0`, drop `coalesce(x, 0)`. If `may_error = ∅`, emit no `$err` column.
3. **Decorrelation:** see B.5.5.
4. **Lookup to join:** `Lookup` in `Row(T)` becomes a pre-aggregated `LEFT JOIN`, or `ASOF` for approximate match. Several lookups against the same table and key share one join.
5. **Aggregate batching:** all `Scalar` aggregates over the same `over` table in one recalculation become one `SELECT` with `FILTER` clauses (one scan).
6. **CSE:** identical sub-expressions (structural hash, as in `formualizer-parse` fingerprinting) are computed once via a lateral alias.
7. **Measure context injection:** for visuals, the measure's `Aggregate.filter` is extended with dashboard filters, and the group keys are added.

## B.7 Frontends (summary)

| Frontend | Parser | Lowers to | Notes |
|---|---|---|---|
| Excel `=` | `formualizer-parse` (spike: confirm it handles source-qualified table refs; otherwise pre-lex `'…'!` ourselves) | full `Expr` / `RelExpr` | canonical printer for round-trip display |
| SQL `sql:` | `sqlparser` 0.64 (DuckDB dialect) | scalar SQL expressions → `Expr`; full queries → `RelExpr::Sql` with extracted deps | no Excel coercions (SQL semantics); `"File"."Table"` naming |
| Python `py:` | `ruff_python_parser` | whitelisted subset: literals, arithmetic, comparisons, `and/or/not`, `x if c else y`, `$col`/`row[...]`, `Table.col`, `.sum()/.mean()/.count()` with `where=`, `lookup(...)`, `round`, `len`, `str.*`, `datetime.date(...)` | anything else → `Udf{provider: PythonKernel}` (out of process, Track F), with a "slow path" warning |
| PRQL `prql:` (feature) | `prqlc::compile(…, Target::Sql(Some(Dialect::DuckDb)))` | `RelExpr::Sql` | relational only; no calculated-column expressions |

## B.8 Runtime helper macros (installed once per DuckDB connection)

```sql
CREATE MACRO xl_round(x, n) AS CAST(round(CAST(x AS DECIMAL(38,12)), n) AS DOUBLE);
CREATE MACRO xl_mod(a, b)  AS CASE WHEN b = 0 THEN NULL ELSE a - b * floor(a / b) END;
CREATE MACRO xl_like(v, pat) AS coalesce(CAST(v AS VARCHAR) ILIKE pat ESCAPE '\', false);
-- xl_crit_match(value, criteria_text) and xl_text(value, fmt): Rust scalar UDFs registered through duckdb-rs
```

## B.9 EBNF: Excel-syntax frontend (MVP subset)

```ebnf
formula         = "=" , expr ;

(* precedence, lowest → highest: comparison < & < +- < */ < ^ < % < unary - < reference ops *)
expr            = comparison ;
comparison      = concat , { comp_op , concat } ;
comp_op         = "=" | "<>" | "<" | "<=" | ">" | ">=" ;
concat          = additive , { "&" , additive } ;
additive        = multiplicative , { ( "+" | "-" ) , multiplicative } ;
multiplicative  = power , { ( "*" | "/" ) , power } ;
power           = percent , { "^" , percent } ;               (* left-assoc, as Excel: 2^3^2 = 64 *)
percent         = unary , { "%" } ;
unary           = { "-" | "+" } , postfix ;                    (* Excel: -2^2 = 4 *)
postfix         = primary ;
primary         = literal
                | call
                | reference
                | name                                          (* LET var, LAMBDA param, defined name *)
                | "(" , expr , ")" ;

literal         = number | string | boolean | error_lit | array_lit ;
number          = digit , { digit } , [ "." , { digit } ] , [ ( "e" | "E" ) , [ "+" | "-" ] , digit , { digit } ]
                | "." , digit , { digit } ;
string          = '"' , { ( char - '"' ) | '""' } , '"' ;
boolean         = "TRUE" | "FALSE" ;                           (* case-insensitive *)
error_lit       = "#NULL!" | "#DIV/0!" | "#VALUE!" | "#REF!" | "#NAME?" | "#NUM!" | "#N/A" ;
array_lit       = "{" , array_row , { ";" , array_row } , "}" ;
array_row       = literal , { "," , literal } ;

call            = func_name , "(" , [ arg , { "," , arg } ] , ")" ;
arg             = [ expr ] ;                                   (* empty arg allowed: XLOOKUP(a,b,c,,-1) *)
func_name       = letter , { letter | digit | "." | "_" } ;    (* e.g. STDEV.S, _xlfn. prefix stripped *)

reference       = [ source_qual , "!" ] , table_name , [ table_spec ]     (* Table1, Table1[Col], f!T[Col] *)
                | bracket_source , table_name , [ table_spec ]            (* accepted alias: [f.parquet]T[Col] *)
                | table_spec                                              (* host table: [@Col], [Col] *)
                | "@" , table_name , col_bracket ;                        (* @Table1[Col] ≡ Table1[@Col] *)

source_qual     = quoted_source | bare_source ;
quoted_source   = "'" , { ( char - "'" ) | "''" } , "'" ;      (* paths, spaces, '@project/…' *)
bare_source     = src_char , { src_char } ;
src_char        = letter | digit | "_" | "." | "-" ;
bracket_source  = "[" , { char - "]" } , "]" ;                 (* only when immediately followed by table_name *)
table_name      = ( letter | "_" | "\" ) , { letter | digit | "_" | "." } ;

table_spec      = "[" , [ spec_body ] , "]" ;
spec_body       = "@" , [ col_name_simple | col_bracket ]      (* [@Col]  [@[Col 1]]  [@] *)
                | col_name_simple                              (* [Col] *)
                | spec_item , { "," , spec_item } ;            (* [[#Totals],[Amount]]  [[A]:[B]] *)
spec_item       = item_bracket | col_bracket , [ ":" , col_bracket ] ;
item_bracket    = "[" , ( "#All" | "#Data" | "#Headers" | "#Totals" | "#This Row" ) , "]" ;
col_bracket     = "[" , col_name_escaped , "]" ;
col_name_simple = col_char , { col_char } ;                    (* no special chars → single brackets OK *)
col_name_escaped= { ( char - ( "[" | "]" | "#" | "'" | "@" ) ) | "'" , ( "[" | "]" | "#" | "'" | "@" ) } ;
name            = ( letter | "_" ) , { letter | digit | "_" | "." } ;

(* Deferred (parsed, bound to #REF! with "not supported in table formulas yet"): A1 refs, R1C1, sheet refs,
   union "," / intersection " " reference operators, 3-D refs. They belong to the cell-grid mode (Track D). *)
```

Notes:
- **Precedence** follows Excel: negation > `%` > `^` > `* /` > `+ -` > `&` > comparisons.
- **Escape characters** in column names (`[ ] # ' @` escaped with `'`) follow the [Microsoft structured references doc](https://support.microsoft.com/en-us/office/using-structured-references-with-excel-tables-f5ed2452-2337-4f71-bed3-c8ae6d2b276e).
- Names are case-insensitive for functions, tables and columns. The catalog keeps the original case for display.

## B.10 Prioritised function backlog (first 120)

- **P0** = M2 (formula layer milestone).
- **P1** = before v0.1.
- **P2** = after v0.1.

Every function lists its IR node class.

**Math and trig (26)**

| Prio | Functions |
|---|---|
| P0 | `SUM`, `SUMIF`, `SUMIFS`, `SUMPRODUCT`, `ROUND`, `ROUNDUP`, `ROUNDDOWN`, `INT`, `TRUNC`, `ABS`, `MOD`, `POWER`, `SQRT`, `PRODUCT` |
| P1 | `MROUND`, `CEILING.MATH`, `FLOOR.MATH`, `SIGN`, `QUOTIENT`, `EXP`, `LN`, `LOG`, `LOG10`, `PI`, `RAND`, `RANDBETWEEN` |

Class: `Aggregate` for `SUM*`/`PRODUCT`/`SUMPRODUCT`, `Call` for the rest. `RAND*` are volatile and seeded per run.

**Statistical (24)**

| Prio | Functions |
|---|---|
| P0 | `AVERAGE`, `AVERAGEIF`, `AVERAGEIFS`, `COUNT`, `COUNTA`, `COUNTBLANK`, `COUNTIF`, `COUNTIFS`, `MIN`, `MAX`, `MINIFS`, `MAXIFS`, `MEDIAN` |
| P1 | `STDEV.S`, `STDEV.P`, `VAR.S`, `VAR.P`, `MODE.SNGL`, `PERCENTILE.INC`, `QUARTILE.INC`, `LARGE`, `SMALL`, `RANK.EQ`, `CORREL` |

Class: `Aggregate`. `RANK.EQ` and `LARGE`/`SMALL` in calculated columns become `Window`.

**Logical (13)**

| Prio | Functions |
|---|---|
| P0 | `IF`, `IFS`, `AND`, `OR`, `NOT`, `IFERROR`, `IFNA`, `SWITCH`, `TRUE`, `FALSE`, `LET` |
| P1 | `XOR`, `LAMBDA` (+ `MAP`, `BYROW`, `REDUCE` in P2) |

Class: `Cond`, `Catch`, `Let`, `Lambda`.

**Text (25)**

| Prio | Functions |
|---|---|
| P0 | `CONCAT`, `CONCATENATE`, `TEXTJOIN`, `LEFT`, `RIGHT`, `MID`, `LEN`, `LOWER`, `UPPER`, `TRIM`, `SUBSTITUTE`, `FIND`, `SEARCH`, `TEXT`, `VALUE` |
| P1 | `PROPER`, `REPLACE`, `EXACT`, `REPT`, `TEXTBEFORE`, `TEXTAFTER`, `NUMBERVALUE`, `CHAR`, `CODE` |
| P2 | `TEXTSPLIT` (array) |

Class: `Call`, except `TEXTJOIN` over a range, which is `Aggregate(StringAgg)`. Excel's `TRIM` collapses inner spaces: `regexp_replace(trim(s), ' +', ' ', 'g')`. `FIND` is case-sensitive (`strpos`); `SEARCH` is case-insensitive with wildcards.

**Date and time (21)**

| Prio | Functions |
|---|---|
| P0 | `DATE`, `TODAY`, `NOW`, `YEAR`, `MONTH`, `DAY`, `EOMONTH`, `EDATE`, `DATEDIF`, `WEEKDAY`, `DATEVALUE` |
| P1 | `TIME`, `HOUR`, `MINUTE`, `SECOND`, `WEEKNUM`, `ISOWEEKNUM`, `DAYS`, `NETWORKDAYS`, `WORKDAY`, `YEARFRAC` |

Class: `Call`. `NETWORKDAYS` and `WORKDAY` use the Rust UDF when a holidays range is passed.

**Lookup, reference and array (20)**

| Prio | Functions |
|---|---|
| P0 | `XLOOKUP`, `VLOOKUP`, `INDEX`, `MATCH`, `XMATCH`, `FILTER`, `SORT`, `UNIQUE`, `CHOOSE` |
| P1 | `SORTBY`, `GROUPBY`, `PIVOTBY`, `TAKE`, `DROP`, `SEQUENCE`, `ROWS`, `COLUMNS`, `HLOOKUP`, `LOOKUP`, `VSTACK` |

Class: `Lookup`, `Rel`, `Window` (`INDEX`/`MATCH` pairs fuse into one `Lookup`).

**Financial (11)**

| Prio | Functions |
|---|---|
| P1 | `PMT`, `PV`, `FV`, `NPER`, `RATE`, `IPMT`, `PPMT`, `NPV`, `IRR` |
| P2 | `XNPV`, `XIRR` |

Class: `Call`. `NPV` and `XNPV` over a range use `Aggregate`. `IRR`, `XIRR` and `RATE` are iterative and become Rust UDFs that return `#NUM!` when they don't converge. Coordinate with Track G (actuarial discounting).

**Information (11)**

| Prio | Functions |
|---|---|
| P0 | `ISBLANK`, `ISNUMBER`, `ISTEXT`, `ISERROR`, `ISNA`, `NA` |
| P1 | `ISERR`, `ISLOGICAL`, `ERROR.TYPE`, `TYPE`, `N` |

Class: mostly resolved at bind time from static types. `ISERROR(x)` becomes `x$err IS NOT NULL`.

**Totals:**
- 151 functions in all, counting `TRUE`/`FALSE` but not the P2 `MAP`/`BYROW`/`REDUCE`.
- **P0 = 79** (M2 scope). This covers the owner's example and most "Excel power user" workbooks.
- P1 = 69 and P2 = 3 (`TEXTSPLIT`, `XNPV`, `XIRR`).
- To fit "first ~120": ship all P0 plus the 41 most-requested P1s. Cut candidates are the less-used P1s: `HLOOKUP`, `LOOKUP`, `VSTACK`, `CHAR`, `CODE`, `N`, `TYPE`, `QUOTIENT`, `CORREL`, `ISOWEEKNUM`, ….

## B.11 Open items for implementation

1. **Spike `formualizer-parse`.** Check: source-qualified table refs (`'f.parquet'!T[C]`); the `_xlfn.` prefix; whether AST spans can map to our diagnostics. If it falls short, write a small Pratt parser with `logos` (MIT/Apache) using the grammar in B.9.
2. **Locale.** Criteria and number parsing use the project locale (decimal comma, `;` argument separator). Formulas are stored canonically as en-US.
3. **Conformance corpus.** Build about 2,000 cases: criteria edge cases, coercions, rounding, dates. Expected values come from Excel and are cross-checked with the formualizer engine. Each case runs on both DuckDB lowering and the reference IR interpreter.
4. **Track D interface.** Cell-level (non-table) formulas and recursive LAMBDAs use the same IR, interpreted by the incremental evaluator instead of being lowered to SQL.

## Sources

- Microsoft: [Using structured references with Excel tables](https://support.microsoft.com/en-us/office/using-structured-references-with-excel-tables-f5ed2452-2337-4f71-bed3-c8ae6d2b276e); [Create an external reference](https://support.microsoft.com/en-us/office/create-an-external-reference-link-to-a-cell-range-in-another-workbook-c98d1803-dd75-4668-ac6a-d7cca2a9b95f); [SUMIFS](https://support.microsoft.com/en-us/office/sumifs-function-c9e748f5-7ea7-455d-9406-611cebce642b); [ERROR.TYPE](https://support.microsoft.com/en-us/office/error-type-function-10958677-7c8d-44f7-ae77-b9a9ee6eefaa); [PIVOTBY](https://support.microsoft.com/en-us/office/pivotby-function-de86516a-90ad-4ced-8522-3a25fac389cf); [GROUPBY/PIVOTBY announcement](https://techcommunity.microsoft.com/blog/excelblog/new-aggregation-functions-groupby-and-pivotby/3965765)
- Community reports on external table references (they work only while the source workbook is open; Excel for the web converts them to static ranges): [Tech Community thread](https://techcommunity.microsoft.com/t5/excel/referencing-cells-from-excel-workbook-to-another-showing-ref/m-p/2701031/highlight/true)
- OASIS OpenFormula: [ODF 1.3 Part 4 (cs01 PDF)](https://docs.oasis-open.org/office/OpenDocument/v1.3/cs01/part4-formula/OpenDocument-v1.3-cs01-part4-formula.pdf), [ISO/IEC 26300 listing](https://www.iso.org/standard/66375.html)
- Rust crates (licences and versions from the crates.io API, 2026-11-21): [formualizer](https://github.com/psu3d0/formualizer) (README: 400+ functions, LET/LAMBDA, benchmarks vs LibreOffice), [formualizer-parse](https://crates.io/crates/formualizer-parse), [IronCalc](https://github.com/ironcalc/IronCalc), [xlformula_engine](https://github.com/jiradaherbst/XLFormula-Engine), [prqlc](https://github.com/PRQL/prql) ([DuckDb dialect source](https://github.com/PRQL/prql/blob/main/prqlc/prqlc/src/sql/dialect.rs)), [sqlparser](https://github.com/apache/datafusion-sqlparser-rs), [polars](https://github.com/pola-rs/polars), [duckdb-rs](https://github.com/duckdb/duckdb-rs), `ruff_python_parser` (crates.io)
- JS: [HyperFormula licensing (GPLv3 key `gpl-v3` or proprietary)](https://hyperformula.handsontable.com/docs/guide/licensing), [formulajs](https://github.com/formulajs/formulajs) (MIT)
- Others: [Grist core](https://github.com/gristlabs/grist-core) (Apache-2.0), [Malloy](https://github.com/malloydata/malloy) (MIT), [Quadratic Source Available License (ScanCode)](https://scancode-licensedb.aboutcode.org/quadratic-sal-2024.html), [DAX calculated columns vs measures](https://learn.microsoft.com/en-us/dax/dax-overview), [Power Query M spec](https://learn.microsoft.com/en-us/powerquery-m/power-query-m-language-specification), [PRQL book](https://prql-lang.org/book/), [Polars expressions](https://docs.pola.rs/user-guide/concepts/expressions-and-contexts/)
- DuckDB features used: [ASOF join](https://duckdb.org/docs/stable/guides/sql_features/asof_join), [FILTER clause](https://duckdb.org/docs/stable/sql/query_syntax/filter), [read_parquet file_row_number](https://duckdb.org/docs/stable/data/parquet/overview), [friendly SQL (lateral aliases, EXCLUDE)](https://duckdb.org/docs/stable/sql/dialect/friendly_sql)
