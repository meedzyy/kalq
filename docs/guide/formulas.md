# Formulas

kalq formulas are written in Excel syntax by default and compile to DuckDB SQL. You can also write DuckDB SQL expressions with `--syntax sql`. Catalog examples are compiled and executed against the formula test fixture. The introductory examples use a `Sales` table.

```sh
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")'
```

## Where formulas run

| Command | What it does |
|---|---|
| `kalq eval '<formula>'` | Evaluates a scalar formula (one value) or a row formula (one value per row, with `--table`). |
| `kalq eval '<formula>' --table Sales --save NAME` | Saves a row formula as a calculated column. Calculated columns appear in the `Sales__calc` view. |
| `kalq eval '<formula>' --show-sql` | Prints the generated SQL. Useful for learning what a formula does. |
| `kalq formula saved` / `kalq formula remove NAME` | Lists or removes saved formulas. |
| `kalq query` | Plain SQL over project tables. |

Syntax options: `--syntax excel` (default) or `--syntax sql`. In SQL mode the input is a DuckDB expression or a `(SELECT ...)` subquery:

```sh
kalq eval --syntax sql '(SELECT SUM("Money Amount") FROM "Sales" WHERE "Category 1" = '\''YES'\'')'
```

## References

### Tables and columns

- `Table[Column]` refers to a whole column in a table. Use it inside an aggregate, such as `SUM(Sales[Money Amount])`.
- Names with spaces or punctuation go in brackets: `Sales[Money Amount]`, `Sales[Category 1]`.
- `[@Column]` refers to the current row. Use it with `--table`. A bare `[Column]` in a row formula returns a whole column and gives `#SPILL!`:

```sh
kalq eval '=[@Money Amount]*2' --table Sales -n 3
```

A formula that returns a whole column without an aggregate gives `#SPILL!`. Wrap it in an aggregate or use `[@Column]`.

### Cross-file references

Files are referenced by their *namespace*. Set one when you import:

```sh
kalq import Sales.csv --name Ext --namespace sales
kalq eval '=SUM(sales!Ext[Money Amount])'
```

- `file!Table[Column]` names a namespace and a table. Use single quotes around the namespace if it has dots or spaces: `'sales.csv'!Other[Money Amount]`.
- A plain `Table[Column]` refers to a table in the main project.

Column spans such as `Sales[[Product]:[Money Amount]]` select adjacent columns. Table functions accept whole tables, column spans, and nested table results.

## Criteria strings

`SUMIF`, `SUMIFS`, `COUNTIF`, `COUNTIFS`, `AVERAGEIF`, `AVERAGEIFS`, `MAXIFS` and `MINIFS` take criteria as Excel-style strings:

| Criteria | Matches |
|---|---|
| `"YES"` | Equal to `YES`. Text comparison is case-insensitive. |
| `"=YES"` | Same as `"YES"`. |
| `"<>YES"` | Not equal to `YES`. |
| `">=100"`, `"<50"` | Numeric comparison. |
| `">="&100` | Concatenated criteria, the same as `">=100"`. |
| `"Wid*"` | Wildcard: `*` matches any run of characters, `?` matches one. |

Examples, all verified:

```sh
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")'                   # 262.59
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "yes")'                   # 262.59 (case-insensitive)
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "<>YES")'                 # 403.25
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Product], "Wid*")'                     # 238.49
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Money Amount], ">="&100)'              # 430.75
kalq eval '=COUNTIFS(Sales[Category 1], "YES", Sales[Money Amount], ">100")'         # 1
kalq eval '=AVERAGEIFS(Sales[Money Amount], Sales[Category 1], "NO", Sales[Product], "Gizmo")'  # 310.25
```

`SUMIFS` and friends take range and criteria in pairs. An unpaired argument is an error: `=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES", Sales[Money Amount])` returns `#VALUE! SUMIFS needs range/criteria pairs`.

## Discovering functions

`kalq formula list` lists the registry catalog. `kalq formula describe NAME` shows
arguments and executable examples. `kalq formula list --markdown` generates the full
reference below. `kalq formula validate FORMULA --table T` checks types and grain
without running a data query; `kalq formula suggest TEXT --table T` maps familiar
phrases to formulas using the table's column names.

Table functions return table grain, so `kalq eval` prints every result column. Compose
functions such as `=TAKE(SORT(Sales,2,-1),10)` or
`=FILTER(Sales,Sales[Amount]>100)`. Running, moving and offset helpers require `--table`. Rank functions use scalar or row grain according to their lookup value.

Kalq extensions include the conditional median/mode/sample-statistic functions,
COUNTUNIQUEIFS, SUMPRODUCTIFS, TOPN, RUNNINGSUM/CUMSUM, MOVINGAVG, LAG/LEAD,
PCTOFTOTAL, and YOY. They compile to DuckDB SQL. Use explicit `order_by` for
reproducible cumulative, moving and offset calculations. YOY compares the current
value with the sum on the same calendar date one year earlier; absent or zero
prior values yield null. LET is supported; LAMBDA bodies are not.

Conditional aggregates share one criteria parser. In addition to Excel comparisons,
blanks, wildcard escapes and case-insensitive text, Kalq supports inclusive `"10..20"`,
AND `">=10,<20"`, OR `"North|South"`, date-column years (`"2024"`),
`"last 30 days"`, `"this year"`, and `"ytd"`. Relative dates use DuckDB's current date.
Malformed structured criteria produce `#VALUE!` and valid-form hints.

Conditional sample statistics use Excel's numeric/null handling and sample divisor
`n-1`; percentiles and quartiles use inclusive linear interpolation.
[Excel AVERAGEIFS](https://support.microsoft.com/en-us/excel/functions/averageifs-function),
[MODE.SNGL](https://support.microsoft.com/en-us/excel/functions/mode-sngl-function), and
[PERCENTILE.INC](https://support.microsoft.com/en-us/excel/functions/percentile-inc-function)
provide the corresponding Excel definitions. Numeric fixtures were checked using
`example-projects/.venv/bin/python` with NumPy and pandas.

## Errors and hints

Errors use Excel's codes. The message says what went wrong and, where it can, how to fix it:

| Code | Example | Message (abridged) |
|---|---|---|
| `#REF!` | `=Sales[Nope]` | column 'Nope' not found in table ... Check the column name (names with spaces go in brackets). |
| `#REF!` | `=SUM(Nope[Money Amount])` | table 'Nope' not found |
| `#NAME?` | `=SUMX(Sales[Money Amount])` | unknown function 'SUMX'. Did you mean SUM? |
| `#VALUE!` | `=1+` | unexpected end of formula: check closing brackets and missing arguments |
| `#VALUE!` | `=SUMIFS(..., Sales[Money Amount])` | SUMIFS needs range/criteria pairs |
| `#DIV/0!` | `=1/0` | `#DIV/0!` (returned as a value, with exit status 0) |
| `#SPILL!` | `=Sales[Money Amount]` | the formula returns a whole column; wrap it in an aggregate such as SUM(...) or use [@Column] |

Unknown function names get a "Did you mean" suggestion when a close match exists.

### Error values in results

A formula that can produce an Excel error also returns a companion column named `<name>$err` holding a number from Excel's `ERROR.TYPE` numbering (`1` `#NULL!`, `2` `#DIV/0!`, `3` `#VALUE!`, `4` `#REF!`, `5` `#NAME?`, `6` `#NUM!`, `7` `#N/A`). The value is null when there is no error.

With `--json`, a formula error exits with status 1 and prints `{"error":{"code":"formula","message":"...","span":{...}},"ok":false}`. The `span` gives the start and end offsets of the offending text in the formula.

## Resolved issue

`=SUM(Sales[Money Amount])/0` returns one scalar `#DIV/0!`, including for an empty table. Scalar operations, IF, IFERROR and ROUND around aggregates preserve scalar grain.

`ROWS(T[col])` and `ROWS(T)` count all table rows, including null cells.
`COLUMNS(T[col])` returns 1; `COLUMNS(T)` returns the table's column count.
Structured column spans and LET-bound table references are supported. `ROW()`
is not required for these dimension functions. For PCA, likelihood fitting,
resampling and quadrature, see [Numerical analysis](analysis.md).

## Relational array options

Arrays are represented as DuckDB relations, with one SQL type per output column.
A FILTER fallback can therefore cause SQL type coercion; for a multi-column array,
it fills the first column and leaves the remaining columns null. Without a fallback,
an empty FILTER raises a SQL execution error containing `#CALC!`, matching Excel's
[empty-array rule](https://support.microsoft.com/en-us/excel/how-to-correct-a-calc-error).
Use `if_empty` for a value fallback. UNIQUE compares rows (`by_col=FALSE`); column
comparison is currently rejected. SORT sorts rows. GROUPBY and PIVOTBY accept one
LAMBDA-free aggregation name at a time and structured ranges without a data header
row (`field_headers=0` or `2`). Supported aggregations are SUM, AVERAGE, COUNT,
MEDIAN, MIN, MAX, ROWS and COUNTA. Numeric aggregates use the same reference-type
rules as scalar formulas; COUNT ignores text and boolean references, while ROWS
counts every row. Group labels use text to accommodate total labels. PIVOTBY
currently supports ascending column-field
order. Evaluate a dynamic pivot as a table before consuming its generated columns
in scalar aggregates. Wildcard lookup mode currently requires a literal pattern.

## Function reference

<!-- Generated by kalq formula list --markdown -->

### ABS

`ABS(number)`

Returns the absolute value of a number.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=ABS(2)
```

### AND

`AND(logical…)`

Returns true when all logical arguments are true.

Returns: boolean; grain: scalar.

- `logical` (boolean, repeating): logical.

```excel
=AND(TRUE,FALSE)
```

### AVERAGE

`AVERAGE(range…)`

Returns the arithmetic mean of numeric values.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=AVERAGE(Table1[Money Amount])
```

### AVERAGEIF

`AVERAGEIF(criteria_range, criteria, [value_range])`

Aggregates values matching one criterion.

Returns: number; grain: scalar.

- `criteria_range` (range): criteria range.
- `criteria` (criteria): criteria.
- `value_range` (range, optional): value range.

```excel
=AVERAGEIF(Table1[Category 1],"YES",Table1[Money Amount])
```

### AVERAGEIFS

`AVERAGEIFS(value_range, criteria_range…, criteria…)`

Averages numeric values whose rows meet every criterion; no numeric matches return #DIV/0!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=AVERAGEIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### CEILING

`CEILING(number, [significance])`

Rounds to a multiple of significance.

Returns: number; grain: scalar.

- `number` (number): number.
- `significance` (number, optional): significance.

```excel
=CEILING(5,2)
```

### CHOOSECOLS

`CHOOSECOLS(array, column_num…)`

Selects columns by positive or negative one-based index.

Returns: table; grain: table.

- `array` (range): array.
- `column_num` (number, repeating): column num.

```excel
=CHOOSECOLS(Table1,1,2)
```

### COLUMNS

`COLUMNS(reference)`

Returns the number of rows or columns in a reference.

Returns: number; grain: scalar.

- `reference` (range): reference.

```excel
=COLUMNS(Table1)
```

### CONCAT

`CONCAT(text…)`

Concatenates text values.

Returns: text; grain: scalar.

- `text` (text, repeating): text.

```excel
=CONCAT("a","b")
```

### CONCATENATE

`CONCATENATE(text…)`

Concatenates text values.

Returns: text; grain: scalar.

- `text` (text, repeating): text.

```excel
=CONCATENATE("a","b")
```

### CORREL

`CORREL(range1, range2)`

Returns the Pearson correlation of paired numeric observations.

Returns: number; grain: scalar.

- `range1` (range): range1.
- `range2` (range): range2.

```excel
=CORREL(Table1[Money Amount],Table1[Qty])
```

### COUNT

`COUNT(range…)`

Counts numeric cells.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=COUNT(Table1[Money Amount])
```

### COUNTA

`COUNTA(range…)`

Counts nonblank cells.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=COUNTA(Table1[Money Amount])
```

### COUNTBLANK

`COUNTBLANK(range…)`

Counts blank cells, including empty text.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=COUNTBLANK(Table1[Money Amount])
```

### COUNTIF

`COUNTIF(criteria_range…, criteria…)`

Counts rows matching criteria.

Returns: number; grain: scalar.

- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=COUNTIF(Table1[Category 1],"YES")
```

### COUNTIFS

`COUNTIFS(criteria_range…, criteria…)`

Counts rows matching criteria.

Returns: number; grain: scalar.

- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=COUNTIFS(Table1[Category 1],"YES")
```

### COUNTUNIQUEIFS

`COUNTUNIQUEIFS(value_range, criteria_range…, criteria…)`

Kalq extension: counts distinct nonnull matching values, ignoring text case.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=COUNTUNIQUEIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### CUMSUM

`CUMSUM(column, [order_by])`

Kalq extension: cumulative numeric sum through the current row in the specified order.

Returns: number; grain: row.

- `column` (range): column.
- `order_by` (range, optional): order by.

```excel
=CUMSUM(Table1[Money Amount],Table1[id])
```

### DATE

`DATE(year, month, day)`

Constructs a date.

Returns: date; grain: scalar.

- `year` (number): year.
- `month` (number): month.
- `day` (number): day.

```excel
=DATE(2026,1,15)
```

### DATEDIF

`DATEDIF(start_date, end_date, unit)`

Returns the difference between dates in the requested unit.

Returns: number; grain: scalar.

- `start_date` (date): start date.
- `end_date` (date): end date.
- `unit` (text): unit.

```excel
=DATEDIF(DATE(2025,1,1),DATE(2026,1,1),"Y")
```

### DAY

`DAY(date)`

Returns a calendar component of a date.

Returns: number; grain: scalar.

- `date` (date): date.

```excel
=DAY(DATE(2026,1,15))
```

### DROP

`DROP(array, rows, [columns])`

Keeps or removes rows from an end of an array.

Returns: table; grain: table.

- `array` (range): array.
- `rows` (number): rows.
- `columns` (number, optional): columns.

```excel
=DROP(Table1,2)
```

### EDATE

`EDATE(start_date, months)`

Shifts a date by calendar months.

Returns: date; grain: scalar.

- `start_date` (date): start date.
- `months` (number): months.

```excel
=EDATE(DATE(2026,1,15),1)
```

### EOMONTH

`EOMONTH(start_date, months)`

Shifts a date by calendar months.

Returns: date; grain: scalar.

- `start_date` (date): start date.
- `months` (number): months.

```excel
=EOMONTH(DATE(2026,1,15),1)
```

### EXP

`EXP(number)`

Returns e raised to a power.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=EXP(2)
```

### FILTER

`FILTER(array, include, [if_empty])`

Returns rows whose include predicate is true.

Returns: table; grain: table.

- `array` (range): array.
- `include` (boolean): include.
- `if_empty` (any, optional): if empty.

```excel
=FILTER(Table1,Table1[id]>2)
```

### FIND

`FIND(find_text, within_text, [start_num])`

Returns the one-based case-sensitive position of text.

Returns: number; grain: scalar.

- `find_text` (text): find text.
- `within_text` (text): within text.
- `start_num` (number, optional): start num.

```excel
=FIND("p","Apple")
```

### FLOOR

`FLOOR(number, [significance])`

Rounds to a multiple of significance.

Returns: number; grain: scalar.

- `number` (number): number.
- `significance` (number, optional): significance.

```excel
=FLOOR(5,2)
```

### GROUPBY

`GROUPBY(row_fields, values, function, [field_headers], [total_depth], [sort_order], [filter_array])`

Groups rows and aggregates values.

Returns: table; grain: table.

- `row_fields` (range): row fields.
- `values` (range): values.
- `function` (name): function.
- `field_headers` (number, optional): field headers.
- `total_depth` (number, optional): total depth.
- `sort_order` (number, optional): sort order.
- `filter_array` (boolean, optional): filter array.

```excel
=GROUPBY(Table1[Category 1],Table1[Money Amount],SUM)
```

### HSTACK

`HSTACK(array…)`

Stacks compatible arrays vertically or horizontally.

Returns: table; grain: table.

- `array` (range, repeating): array.

```excel
=HSTACK(Table1[id],Table1[Qty])
```

### IF

`IF(condition, value_if_true, [value_if_false])`

Returns one of two values depending on a condition.

Returns: any; grain: scalar.

- `condition` (boolean): condition.
- `value_if_true` (any): value if true.
- `value_if_false` (any, optional): value if false.

```excel
=IF(TRUE,1,0)
```

### IFERROR

`IFERROR(value, fallback)`

Replaces an Excel error with a fallback value.

Returns: any; grain: scalar.

- `value` (any): value.
- `fallback` (any): fallback.

```excel
=IFERROR(NA(),0)
```

### IFNA

`IFNA(value, fallback)`

Replaces an Excel error with a fallback value.

Returns: any; grain: scalar.

- `value` (any): value.
- `fallback` (any): fallback.

```excel
=IFNA(NA(),0)
```

### IFS

`IFS(condition…, value…)`

Returns the value of the first true condition.

Returns: any; grain: scalar.

- `condition` (boolean, repeating): condition.
- `value` (any, repeating): value.

```excel
=IFS(TRUE,1)
```

### INDEX

`INDEX(array, row_num, [column_num])`

Returns a value at a one-based position.

Returns: any; grain: scalar.

- `array` (range): array.
- `row_num` (number): row num.
- `column_num` (number, optional): column num.

```excel
=INDEX(Table1[Money Amount],1)
```

### INT

`INT(number)`

Rounds down toward negative infinity to an integer.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=INT(2)
```

### ISBLANK

`ISBLANK(value)`

Tests whether a value is blank.

Returns: boolean; grain: scalar.

- `value` (any): value.

```excel
=ISBLANK(1)
```

### ISERROR

`ISERROR(value)`

Tests whether a value is any Excel error.

Returns: boolean; grain: scalar.

- `value` (any): value.

```excel
=ISERROR(1)
```

### ISNA

`ISNA(value)`

Tests whether a value is the #N/A error.

Returns: boolean; grain: scalar.

- `value` (any): value.

```excel
=ISNA(1)
```

### ISNUMBER

`ISNUMBER(value)`

Tests whether a value is numeric.

Returns: boolean; grain: scalar.

- `value` (any): value.

```excel
=ISNUMBER(1)
```

### ISTEXT

`ISTEXT(value)`

Tests whether a value is text.

Returns: boolean; grain: scalar.

- `value` (any): value.

```excel
=ISTEXT(1)
```

### LAG

`LAG(column, n, [order_by])`

Kalq extension: value n rows before the current row, or null when absent.

Returns: any; grain: row.

- `column` (range): column.
- `n` (number): n.
- `order_by` (range, optional): order by.

```excel
=LAG(Table1[Money Amount],2,Table1[id])
```

### LEAD

`LEAD(column, n, [order_by])`

Kalq extension: value n rows after the current row, or null when absent.

Returns: any; grain: row.

- `column` (range): column.
- `n` (number): n.
- `order_by` (range, optional): order by.

```excel
=LEAD(Table1[Money Amount],2,Table1[id])
```

### LEFT

`LEFT(text, [num_chars])`

Returns characters from the beginning of text.

Returns: text; grain: scalar.

- `text` (text): text.
- `num_chars` (number, optional): num chars.

```excel
=LEFT("Apple",2)
```

### LEN

`LEN(text)`

Returns the number of characters in text.

Returns: number; grain: scalar.

- `text` (text): text.

```excel
=LEN("Apple")
```

### LET

`LET(name…, value…, calculation)`

Binds names to expressions within a formula.

Returns: any; grain: scalar.

- `name` (name, repeating): name.
- `value` (any, repeating): value.
- `calculation` (any): calculation.

```excel
=LET(x,2,x*x)
```

### LN

`LN(number)`

Returns the natural logarithm; nonpositive inputs return #NUM!.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=LN(2)
```

### LOG10

`LOG10(number)`

Returns the base-10 logarithm.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=LOG10(2)
```

### LOWER

`LOWER(text)`

Converts text to lowercase.

Returns: text; grain: scalar.

- `text` (text): text.

```excel
=LOWER("Apple")
```

### MATCH

`MATCH(lookup_value, lookup_array, [match_type])`

Returns the one-based matching position.

Returns: number; grain: scalar.

- `lookup_value` (any): lookup value.
- `lookup_array` (range): lookup array.
- `match_type` (number, optional): match type.

```excel
=MATCH(1,Table1[id],0)
```

### MAX

`MAX(range…)`

Returns the largest numeric value.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=MAX(Table1[Money Amount])
```

### MAXIFS

`MAXIFS(value_range, criteria_range…, criteria…)`

Returns the largest matching value, or zero when no values match.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=MAXIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### MEANIFS

`MEANIFS(value_range, criteria_range…, criteria…)`

Averages numeric values whose rows meet every criterion; no numeric matches return #DIV/0!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=MEANIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### MEDIAN

`MEDIAN(range…)`

Returns the middle numeric value or the mean of the two middle values.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=MEDIAN(Table1[Money Amount])
```

### MEDIANIF

`MEDIANIF(criteria_range, criteria, [value_range])`

Kalq extension: median of numeric values matching a single criterion.

Returns: number; grain: scalar.

- `criteria_range` (range): criteria range.
- `criteria` (criteria): criteria.
- `value_range` (range, optional): value range.

```excel
=MEDIANIF(Table1[Category 1],"YES",Table1[Money Amount])
```

### MEDIANIFS

`MEDIANIFS(value_range, criteria_range…, criteria…)`

Kalq extension: median of matching numeric values; no numeric matches return #NUM!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=MEDIANIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### MID

`MID(text, start_num, num_chars)`

Returns characters starting at a position.

Returns: text; grain: scalar.

- `text` (text): text.
- `start_num` (number): start num.
- `num_chars` (number): num chars.

```excel
=MID("Apple",2,2)
```

### MIN

`MIN(range…)`

Returns the smallest numeric value.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=MIN(Table1[Money Amount])
```

### MINIFS

`MINIFS(value_range, criteria_range…, criteria…)`

Returns the smallest matching value, or zero when no values match.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=MINIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### MOD

`MOD(number, parameter)`

Returns a remainder with the sign of the divisor.

Returns: number; grain: scalar.

- `number` (number): number.
- `parameter` (number): parameter.

```excel
=MOD(5,2)
```

### MODEIFS

`MODEIFS(value_range, criteria_range…, criteria…)`

Kalq extension: most frequent matching numeric value; no repeats return #N/A, ties choose the smallest value.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=MODEIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### MONTH

`MONTH(date)`

Returns a calendar component of a date.

Returns: number; grain: scalar.

- `date` (date): date.

```excel
=MONTH(DATE(2026,1,15))
```

### MOVINGAVG

`MOVINGAVG(column, n, [order_by])`

Kalq extension: mean of the current and preceding n-1 rows; ignores null values and uses partial initial windows.

Returns: number; grain: row.

- `column` (range): column.
- `n` (number): n.
- `order_by` (range, optional): order by.

```excel
=MOVINGAVG(Table1[Money Amount],2,Table1[id])
```

### NA

`NA()`

Returns the Excel #N/A error.

Returns: number; grain: scalar.


```excel
=NA()
```

### NOT

`NOT(logical)`

Negates a Boolean.

Returns: boolean; grain: scalar.

- `logical` (boolean): logical.

```excel
=NOT(TRUE)
```

### OR

`OR(logical…)`

Returns true when any logical argument is true.

Returns: boolean; grain: scalar.

- `logical` (boolean, repeating): logical.

```excel
=OR(TRUE,FALSE)
```

### PCTOFTOTAL

`PCTOFTOTAL(column, [group])`

Kalq extension: current numeric value divided by the partition total; zero totals return null.

Returns: number; grain: row.

- `column` (range): column.
- `group` (range, optional): group.

```excel
=PCTOFTOTAL(Table1[Money Amount])
```

### PERCENTILE

`PERCENTILE(range, k)`

Returns an inclusive interpolated percentile or quartile.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.

```excel
=PERCENTILE(Table1[Money Amount],1)
```

### PERCENTILE.INC

`PERCENTILE.INC(range, k)`

Returns an inclusive interpolated percentile or quartile.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.

```excel
=PERCENTILE.INC(Table1[Money Amount],1)
```

### PERCENTILEIFS

`PERCENTILEIFS(range, k, criteria_range…, criteria…)`

Kalq extension: inclusive linearly interpolated percentile of matching numeric values; k must be in 0..1.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=PERCENTILEIFS(Table1[Money Amount],1,Table1[Category 1],"YES")
```

### PERCENTRANK

`PERCENTRANK(array, x, [significance])`

Returns the inclusive interpolated fractional rank, truncated to significance decimal digits (default 3).

Returns: number; grain: row.

- `array` (range): array.
- `x` (number): x.
- `significance` (number, optional): significance.

```excel
=PERCENTRANK(Table1[Money Amount],[@Money Amount])
```

### PIVOTBY

`PIVOTBY(row_fields, col_fields, values, function, [field_headers], [row_total_depth], [row_sort_order], [col_total_depth], [col_sort_order], [filter_array])`

Groups values along row and column axes.

Returns: table; grain: table.

- `row_fields` (range): row fields.
- `col_fields` (range): col fields.
- `values` (range): values.
- `function` (name): function.
- `field_headers` (number, optional): field headers.
- `row_total_depth` (number, optional): row total depth.
- `row_sort_order` (number, optional): row sort order.
- `col_total_depth` (number, optional): col total depth.
- `col_sort_order` (number, optional): col sort order.
- `filter_array` (boolean, optional): filter array.

```excel
=PIVOTBY(Table1[Category 1],Table1[Flag],Table1[Money Amount],SUM)
```

### POWER

`POWER(number, parameter)`

Raises a number to a power.

Returns: number; grain: scalar.

- `number` (number): number.
- `parameter` (number): parameter.

```excel
=POWER(5,2)
```

### QUARTILE

`QUARTILE(range, k)`

Returns an inclusive interpolated percentile or quartile.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.

```excel
=QUARTILE(Table1[Money Amount],1)
```

### QUARTILE.INC

`QUARTILE.INC(range, k)`

Returns an inclusive interpolated percentile or quartile.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.

```excel
=QUARTILE.INC(Table1[Money Amount],1)
```

### QUARTILEIFS

`QUARTILEIFS(range, k, criteria_range…, criteria…)`

Kalq extension: inclusive quartile of matching numeric values; quart must be an integer in 0..4.

Returns: number; grain: scalar.

- `range` (range): range.
- `k` (number): k.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=QUARTILEIFS(Table1[Money Amount],1,Table1[Category 1],"YES")
```

### RANK.AVG

`RANK.AVG(number, reference, [order])`

Returns the average rank for tied values; order 0 is descending and any nonzero order is ascending.

Returns: number; grain: row.

- `number` (number): number.
- `reference` (range): reference.
- `order` (number, optional): order.

```excel
=RANK.AVG([@Money Amount],Table1[Money Amount])
```

### RANK.EQ

`RANK.EQ(number, reference, [order])`

Returns the first rank for tied values; order 0 is descending and any nonzero order is ascending.

Returns: number; grain: row.

- `number` (number): number.
- `reference` (range): reference.
- `order` (number, optional): order.

```excel
=RANK.EQ([@Money Amount],Table1[Money Amount])
```

### RIGHT

`RIGHT(text, [num_chars])`

Returns characters from the end of text.

Returns: text; grain: scalar.

- `text` (text): text.
- `num_chars` (number, optional): num chars.

```excel
=RIGHT("Apple",2)
```

### ROUND

`ROUND(number, parameter)`

Rounds to the specified decimal digits, with halfway values away from zero.

Returns: number; grain: scalar.

- `number` (number): number.
- `parameter` (number): parameter.

```excel
=ROUND(5,2)
```

### ROUNDDOWN

`ROUNDDOWN(number, parameter)`

Rounds toward zero to the specified decimal digits.

Returns: number; grain: scalar.

- `number` (number): number.
- `parameter` (number): parameter.

```excel
=ROUNDDOWN(5,2)
```

### ROUNDUP

`ROUNDUP(number, parameter)`

Rounds away from zero to the specified decimal digits.

Returns: number; grain: scalar.

- `number` (number): number.
- `parameter` (number): parameter.

```excel
=ROUNDUP(5,2)
```

### ROWS

`ROWS(reference)`

Returns the number of rows or columns in a reference.

Returns: number; grain: scalar.

- `reference` (range): reference.

```excel
=ROWS(Table1)
```

### RUNNINGSUM

`RUNNINGSUM(column, [order_by])`

Kalq extension: cumulative numeric sum through the current row in the specified order.

Returns: number; grain: row.

- `column` (range): column.
- `order_by` (range, optional): order by.

```excel
=RUNNINGSUM(Table1[Money Amount],Table1[id])
```

### SEARCH

`SEARCH(find_text, within_text, [start_num])`

Returns the one-based case-insensitive position of text.

Returns: number; grain: scalar.

- `find_text` (text): find text.
- `within_text` (text): within text.
- `start_num` (number, optional): start num.

```excel
=SEARCH("p","Apple")
```

### SEQUENCE

`SEQUENCE(rows, [columns], [start], [step])`

Returns a rectangular sequence of numbers in row-major order.

Returns: table; grain: table.

- `rows` (number): rows.
- `columns` (number, optional): columns.
- `start` (number, optional): start.
- `step` (number, optional): step.

```excel
=SEQUENCE(3,2,1,1)
```

### SIGN

`SIGN(number)`

Returns -1, 0, or 1 according to the sign of a number.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=SIGN(2)
```

### SORT

`SORT(array, [sort_index], [sort_order])`

Sorts an array by a one-based column index.

Returns: table; grain: table.

- `array` (range): array.
- `sort_index` (number, optional): sort index.
- `sort_order` (number, optional): sort order.

```excel
=SORT(Table1,1,1)
```

### SORTBY

`SORTBY(array, by_array…, [sort_order])`

Sorts an array by corresponding columns.

Returns: table; grain: table.

- `array` (range): array.
- `by_array` (range, repeating): by array.
- `sort_order` (number, optional): sort order.

```excel
=SORTBY(Table1,Table1[id],1)
```

### SQRT

`SQRT(number)`

Returns the nonnegative square root; negative inputs return #NUM!.

Returns: number; grain: scalar.

- `number` (number): number.

```excel
=SQRT(2)
```

### STDEV

`STDEV(range…)`

Returns the sample standard deviation, using n-1.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=STDEV(Table1[Money Amount])
```

### STDEV.P

`STDEV.P(range…)`

Returns the population standard deviation, using n.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=STDEV.P(Table1[Money Amount])
```

### STDEV.S

`STDEV.S(range…)`

Returns the sample standard deviation, using n-1.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=STDEV.S(Table1[Money Amount])
```

### STDEV.S.IFS

`STDEV.S.IFS(value_range, criteria_range…, criteria…)`

Kalq extension: sample standard deviation of matching numeric values; fewer than two return #DIV/0!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=STDEV.S.IFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### STDEVIFS

`STDEVIFS(value_range, criteria_range…, criteria…)`

Kalq extension: sample standard deviation of matching numeric values; fewer than two return #DIV/0!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=STDEVIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### STDEVP

`STDEVP(range…)`

Returns the population standard deviation, using n.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=STDEVP(Table1[Money Amount])
```

### SUBSTITUTE

`SUBSTITUTE(text, old_text, new_text, [instance_num])`

Replaces matching text.

Returns: text; grain: scalar.

- `text` (text): text.
- `old_text` (text): old text.
- `new_text` (text): new text.
- `instance_num` (number, optional): instance num.

```excel
=SUBSTITUTE("Apple","p","b")
```

### SUM

`SUM(range…)`

Adds numeric values, ignoring null range cells.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=SUM(Table1[Money Amount])
```

### SUMIF

`SUMIF(criteria_range, criteria, [value_range])`

Aggregates values matching one criterion.

Returns: number; grain: scalar.

- `criteria_range` (range): criteria range.
- `criteria` (criteria): criteria.
- `value_range` (range, optional): value range.

```excel
=SUMIF(Table1[Category 1],"YES",Table1[Money Amount])
```

### SUMIFS

`SUMIFS(value_range, criteria_range…, criteria…)`

Sums numeric values whose rows meet every criterion.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=SUMIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### SUMPRODUCTIFS

`SUMPRODUCTIFS(range1, range2, criteria_range…, criteria…)`

Sums pairwise products from two ranges over matching rows (Kalq extension).

Returns: number; grain: scalar.

- `range1` (range): range1.
- `range2` (range): range2.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=SUMPRODUCTIFS(Table1[Money Amount],Table1[Qty],Table1[Category 1],"YES")
```

### SWITCH

`SWITCH(expression, value…, result…, [default])`

Returns the result associated with a matching value.

Returns: any; grain: scalar.

- `expression` (any): expression.
- `value` (any, repeating): value.
- `result` (any, repeating): result.
- `default` (any, optional): default.

```excel
=SWITCH(1,1,"one","other")
```

### TAKE

`TAKE(array, rows, [columns])`

Keeps or removes rows from an end of an array.

Returns: table; grain: table.

- `array` (range): array.
- `rows` (number): rows.
- `columns` (number, optional): columns.

```excel
=TAKE(Table1,2)
```

### TEXT

`TEXT(value, format_text)`

Formats a value using an Excel format.

Returns: text; grain: scalar.

- `value` (any): value.
- `format_text` (text): format text.

```excel
=TEXT(12.5,"0.00")
```

### TEXTJOIN

`TEXTJOIN(delimiter, ignore_empty, text…)`

Joins text values using a delimiter.

Returns: text; grain: scalar.

- `delimiter` (text): delimiter.
- `ignore_empty` (boolean): ignore empty.
- `text` (text, repeating): text.

```excel
=TEXTJOIN(",",TRUE,"a","b")
```

### TODAY

`TODAY()`

Returns the current date.

Returns: date; grain: scalar.


```excel
=TODAY()
```

### TOPN

`TOPN(n, array, by, [asc])`

Kalq extension: returns the first n rows ordered by a column.

Returns: table; grain: table.

- `n` (number): n.
- `array` (range): array.
- `by` (range): by.
- `asc` (boolean, optional): asc.

```excel
=TOPN(2,Table1,Table1[Money Amount])
```

### TRIM

`TRIM(text)`

Removes leading and trailing spaces and collapses repeated spaces.

Returns: text; grain: scalar.

- `text` (text): text.

```excel
=TRIM("Apple")
```

### UNIQUE

`UNIQUE(array, [by_col], [exactly_once])`

Returns distinct rows of an array.

Returns: table; grain: table.

- `array` (range): array.
- `by_col` (boolean, optional): by col.
- `exactly_once` (boolean, optional): exactly once.

```excel
=UNIQUE(Table1[Category 1])
```

### UPPER

`UPPER(text)`

Converts text to uppercase.

Returns: text; grain: scalar.

- `text` (text): text.

```excel
=UPPER("Apple")
```

### VALUE

`VALUE(text)`

Converts numeric text to a number.

Returns: number; grain: scalar.

- `text` (text): text.

```excel
=VALUE("12.5")
```

### VAR

`VAR(range…)`

Returns sample variance, using n-1.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=VAR(Table1[Money Amount])
```

### VAR.P

`VAR.P(range…)`

Returns population variance, using n.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=VAR.P(Table1[Money Amount])
```

### VAR.S

`VAR.S(range…)`

Returns sample variance, using n-1.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=VAR.S(Table1[Money Amount])
```

### VARIFS

`VARIFS(value_range, criteria_range…, criteria…)`

Kalq extension: sample variance of matching numeric values; fewer than two return #DIV/0!.

Returns: number; grain: scalar.

- `value_range` (range): value range.
- `criteria_range` (range, repeating): criteria range.
- `criteria` (criteria, repeating): criteria.

```excel
=VARIFS(Table1[Money Amount],Table1[Category 1],"YES")
```

### VARP

`VARP(range…)`

Returns population variance, using n.

Returns: number; grain: scalar.

- `range` (range, repeating): range.

```excel
=VARP(Table1[Money Amount])
```

### VLOOKUP

`VLOOKUP(lookup_value, table_array, col_index_num, [range_lookup])`

Looks up a key in the first column of a table.

Returns: any; grain: scalar.

- `lookup_value` (any): lookup value.
- `table_array` (range): table array.
- `col_index_num` (number): col index num.
- `range_lookup` (boolean, optional): range lookup.

```excel
=VLOOKUP(1,Table1,2,FALSE)
```

### VSTACK

`VSTACK(array…)`

Stacks compatible arrays vertically or horizontally.

Returns: table; grain: table.

- `array` (range, repeating): array.

```excel
=VSTACK(Table1[id],Table1[Qty])
```

### WEEKDAY

`WEEKDAY(date)`

Returns a calendar component of a date.

Returns: number; grain: scalar.

- `date` (date): date.

```excel
=WEEKDAY(DATE(2026,1,15))
```

### XLOOKUP

`XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])`

Looks up a key and returns the corresponding value.

Returns: any; grain: scalar.

- `lookup_value` (any): lookup value.
- `lookup_array` (range): lookup array.
- `return_array` (range): return array.
- `if_not_found` (any, optional): if not found.
- `match_mode` (number, optional): match mode.
- `search_mode` (number, optional): search mode.

```excel
=XLOOKUP(1,Table1[id],Table1[Money Amount])
```

### XMATCH

`XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])`

Returns a one-based lookup position, with exact, approximate or wildcard matching and forward/reverse search.

Returns: number; grain: scalar.

- `lookup_value` (any): lookup value.
- `lookup_array` (range): lookup array.
- `match_mode` (number, optional): match mode.
- `search_mode` (number, optional): search mode.

```excel
=XMATCH(1,Table1[id],0,1)
```

### XOR

`XOR(logical…)`

Returns true when an odd number of logical arguments are true.

Returns: boolean; grain: scalar.

- `logical` (boolean, repeating): logical.

```excel
=XOR(TRUE,FALSE)
```

### YEAR

`YEAR(date)`

Returns a calendar component of a date.

Returns: number; grain: scalar.

- `date` (date): date.

```excel
=YEAR(DATE(2026,1,15))
```

### YOY

`YOY(column, date_column)`

Kalq extension: current value divided by the total on the same calendar date one year earlier, minus one; absent or zero prior values return null.

Returns: number; grain: row.

- `column` (range): column.
- `date_column` (range): date column.

```excel
=YOY(Table1[Money Amount],Table1[Date])
```

### Saved errors and totals

A saved row formula retains its `<name>$err` companion in `<table>__calc`.
The companion contains Excel's error number, or NULL for a successful row.
`eval --save` reports the error row count over the whole result, before the display limit.
Query results and the Studio grid show the error literal when both columns are selected.
CSV and Excel exports retain the numeric companion: check it before using the values.
Selecting only the value column in SQL omits this companion; include `<name>$err` too.
Shared query, rows, chart and measure results include warnings for saved calculated
views with errors, including indirect references through saved SQL views. Each warning
gives the column and count and says those rows are left out of totals. Counts cover
the whole calculated view, irrespective of query filters or row limits. Selecting only
the value column still carries the warning. Saved chart HTML includes warning text.
Studio shows the same text above the grid, in notebook cells and beside charts. Each
dashboard tile shows it under its title, and exported dashboard pages keep it.
SQL SUM still ignores the NULL value in an error row. The warning does not change SQL totals.

Excel row formulas can reference another saved Excel row column on the same table.
The saved expression is expanded before binding, including its errors. Circular or
more than 64 nested references are refused. SQL saved-column chaining is not supported.
