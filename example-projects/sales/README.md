# Sales at a small shop

Six purchases, three products, two regions. Which product brought in the most money?

## Try it

Run these from the extracted folder in Terminal or PowerShell. On Windows use
`.\kalq.exe` and `.\kalq-studio.exe` for the two programs.

```sh
./kalq --project example-projects/sales query "SELECT Product, sum(Amount) AS Total FROM Sales GROUP BY Product ORDER BY Total DESC"
./kalq-studio --project example-projects/sales
```

Widget leads with 120, followed by Gadget with 60 and Gizmo with 50. Open
**Sales** in Studio to see all six purchases, then open the saved **by_product**
chart. Keep the terminal open while you work. Press Ctrl+C there to stop.

**Data source and licence** — Fictional sales and product categories created for Kalq, Apache-2.0.
