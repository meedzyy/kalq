# Kalq for Excel users

If you receive a new sales file every month, a Kalq project can keep the questions you ask of it. If you need to lay out an invoice, edit individual figures or circulate a workbook with macros, stay in Excel.

## Translate the parts you know

| Excel | Kalq | What changes |
|---|---|---|
| Workbook | Project folder | Keep `project.yaml`, data and saved definitions together. |
| Sheet or named table | Table | Each column has a name and a type. Put separate ranges in separate tables. |
| Cell formula filled down | Column formula | `[@Amount]` means this row, `Sales[Amount]` means the whole column. |
| PivotTable | Grouped SQL query or chart aggregation | State the grouping and calculation explicitly. |
| Chart | Saved chart specification | Edit the settings in Studio and render a new HTML file to share. |

## Use the same starting data

Follow [installation and PATH setup](how-to.md#1-get-the-programs). In a fresh terminal set up as described there, start at the extracted folder or source root. Copy the sample into a new project.

```sh
kalq init excel-demo
cd excel-demo
kalq import ../example-projects/sales/data/Sales.csv
kalq import ../example-projects/sales/data/Products.csv
```

For the Excel side, open the two CSV files, copy each into a sheet in the same workbook, use **Insert → Table** with headers, and name the tables Sales and Products. The exercises use six sales and three product categories.

## Look up a category

**Excel** — in a blank cell, enter `=XLOOKUP("Gadget",Products[Product],Products[Category])`. With VLOOKUP use `=VLOOKUP("Gadget",Products,2,FALSE)` with Product on the left.

**Kalq** — run one of the following.

```sh
kalq eval '=XLOOKUP("Gadget",Products[Product],Products[Category])'
kalq query "SELECT Category FROM Products WHERE Product = 'Gadget'"
```

The formula prints `Electronics`. A query can return several matches if the lookup key repeats. Check for duplicates before using a lookup table in a join.

## Sum purchases for one region

**Excel** — enter `=SUMIFS(Sales[Amount],Sales[Region],"East")`.

**Kalq** — the same expression works. The outer single quotes belong to the shell.

```sh
kalq eval '=SUMIFS(Sales[Amount],Sales[Region],"East")'
kalq query "SELECT sum(Amount) AS Total FROM Sales WHERE Region = 'East'"
```

Both give **140**. To calculate the unit price on every row, enter `=[@Amount]/[@Units]` in an Excel table column or save it in Kalq.

```sh
kalq eval '=[@Amount]/[@Units]' --table Sales --save Price
```

The Sales table itself does not change. The saved column appears in a view called `Sales__calc`, with two underscores. See it with `kalq query "SELECT Product, Price FROM Sales__calc"`.

## Build a pivot and a chart

**Excel** — select Sales, choose **Insert → PivotTable**, drag Product to Rows and Amount to Values. Choose Sum and sort largest first. Insert a clustered column chart from the pivot.

**Kalq** — group by Product, then tell the chart to sum Amount for each product.

```sh
kalq query "SELECT Product, sum(Amount) AS Total FROM Sales GROUP BY Product ORDER BY Total DESC"
kalq chart Sales --mark bar --x Product --y Amount --agg sum --save by_product --out sales.html
```

```text
Product  Total
-------  -----
Widget     120
Gadget      60
Gizmo       50
(3 rows)
```

Open `sales.html`. Check that the three bars sum to 230. In Studio, open **by_product** under Saved charts to change the design.

## Bring a workbook in and take results back

Export the pivot to a new workbook. Open it in Excel and check the three rows. Import it again under a different table name to check the round trip.

```sh
kalq query "SELECT Product, sum(Amount) AS Total FROM Sales GROUP BY Product ORDER BY Total DESC" --out Summary.xlsx
kalq import Summary.xlsx --name Summary
kalq describe Summary
kalq export Summary --out Summary.csv
```

For your own file, replace Summary.xlsx with its quoted path. Work from a copy. Recalculate and save the workbook in Excel before importing. For several sheets, export each desired range to a separate CSV for explicit control. Check leading zeroes, blank cells and dates against the original.

**Keep Excel** for arbitrary cell placement, collaborative workbook edits, VBA, complex print layouts and exact formula compatibility. **Choose Kalq** for repeatable transformations over named columns, SQL across files and portable HTML reports. You can use both by exchanging flat tables.
