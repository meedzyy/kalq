# A season in a vegetable garden

Five vegetables, six months (October to March). How many kilos did each one give?

Every number is invented for this example. It is not a record of any real garden.

## Try it

Run these from the extracted folder in Terminal or PowerShell. On Windows use
`.\kalq.exe` and `.\kalq-studio.exe` for the two programs.

```sh
./kalq --project example-projects/garden query "SELECT Crop, sum(Kilos) AS Total FROM Harvest GROUP BY Crop ORDER BY Total DESC"
./kalq-studio --project example-projects/garden
```

Corn leads with 120 kilos, then Beans 56, Chard 45, Kale 28 and Peas 26. The whole
garden gave 275 kilos. In Studio, open **Harvest** to see the 30 rows, then open the
saved **by_crop** chart. Keep the terminal open while you work. Press Ctrl+C there to stop.

**Data source and licence** — Fictional garden figures created for Kalq, Apache-2.0.
