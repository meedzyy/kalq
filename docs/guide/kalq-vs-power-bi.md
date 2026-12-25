# Kalq for Power BI users

Use this walkthrough to rebuild a small report from its inputs. Start with the original tables and calculation rules. Kalq cannot open a PBIX report or translate a DAX model automatically.

## Translate the workflow

| Power BI | Kalq | Practical difference |
|---|---|---|
| Power Query | Import, Clean and SQL | Inspect data types and express transformations as steps or queries. M scripts do not transfer. |
| Data model and relationships | Model, cross-table references and SQL joins | Check key uniqueness and which side contains many rows. |
| Calculated columns and DAX measures | Row formulas, named measures and SQL aggregates | Recreate the intent and test each filter. DAX context semantics differ. |
| Visual | Chart specification | Map fields to axes, a mark and an aggregation. |
| Report page | Dashboard | Arrange saved charts and export a snapshot. |
| Publish to the service | Standalone HTML or project bundle | Recipients get files. You control distribution and updates. |

## 1. Load and inspect the tables

Follow the [installation and PATH steps](how-to.md#1-get-the-programs) and start in the extracted folder or repository root. In Power BI you would choose Get Data, inspect both CSV files in Power Query and apply changes. Here, import a copy and check the Amount column and the product keys.

```sh
kalq init bi-demo
cd bi-demo
kalq import ../example-projects/sales/data/Sales.csv
kalq import ../example-projects/sales/data/Products.csv
kalq clean profile Sales
kalq query "SELECT Product, count(*) AS copies FROM Products GROUP BY Product HAVING count(*) > 1"
```

Expect no duplicate product keys. Every row in Sales represents a purchase. Products should have one row per product. Joining to a duplicated key could count a sale twice.

## 2. Relate the tables and check totals

In Model view, you would relate many sales to one product. Register that relationship and inspect its health.

```sh
kalq model relate Sales.Product Products.Product
kalq model health
kalq query "SELECT p.Category, sum(s.Amount) AS Total FROM Sales s JOIN Products p USING (Product) GROUP BY p.Category ORDER BY Total DESC"
```

```text
Category     Total
-----------  -----
Tools          170
Electronics     60
(2 rows)
```

The explicit SQL join shows exactly how categories were matched. It also works independently of the model relationship. An inner join drops unmatched sales. The two category totals add to 230, the original total.

## 3. Rebuild a measure and test a filter

For the DAX measure `Revenue = SUM(Sales[Amount])`, define this Kalq measure. Compare the full result with the equivalent of selecting East in a slicer.

```sh
kalq measure add Revenue --table Sales --formula '=SUM(Sales[Amount])'
kalq measure eval Revenue
kalq measure eval Revenue --where "Region = 'East'"
```

Check the value field for **230** and **140** respectively. For a ratio, decide whether you want the ratio of sums or the average of individual ratios before writing the expression. For time intelligence or complex filter context, compare against known totals from the original report.

## 4. Build and distribute the report

In Power BI you would select a column chart, assign Product to the axis and sum Amount. Save two chart definitions here and combine them.

```sh
kalq chart Sales --mark bar --x Product --y Amount --agg sum --save products --out products.html
kalq chart Sales --mark bar --x Region --y Amount --agg sum --save regions --out regions.html
kalq dashboard --charts products,regions --title "Shop sales" --out report.html
kalq bundle --out report.zip
kalq verify-bundle report.zip
```

Open **report.html** locally. Widget should lead at 120. To explore and arrange visuals in the browser, run `kalq-studio` from bi-demo, open the saved charts and choose **Dashboard**. See the [Studio guide](studio.md).

Share reviewed HTML with a reader who only needs a snapshot. A bundle includes underlying data for another analyst. Never rely on a visual filter to hide sensitive rows. Create an approved subset before exporting. Rebuild the files when data changes.

## Which one fits?

**Choose Power BI** for a managed publishing service, access policies, scheduled refresh, shared semantic models or existing reports with complex DAX. Kalq has **no hosted service, row-level security or built-in scheduled refresh**.

**Choose Kalq** for local work with versioned text definitions, repeatable commands, SQL and reports that travel on a drive. You can also export a checked CSV from Kalq and use it as an input to a Power BI report.
