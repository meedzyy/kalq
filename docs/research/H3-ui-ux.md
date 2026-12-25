# Track H3: UI/UX excellence for Kalq Studio

*Research date: 2026-11-23. Scope: beauty, ease of use, the first five minutes, power-user speed and novel visuals in Kalq Studio (`crates/server/web`). Inputs: docs/research A and E, a code read of the web UI, and a live look at `target/debug/kalq-studio --project example-projects/world-economy/kalq-project` at 1440×900 (screenshots were taken for review only and then deleted).*

---

## 1. Principles distilled, with evidence

**P1. Direct manipulation of the thing itself, not of a form describing it.** Xerox Star (1981) set the rule "what you see is what you get" with visible objects you act on, and its designers wrote that the user should be "seeing and pointing" rather than "remembering and typing" ([Smith et al., *Designing the Star User Interface*](https://www.digibarn.com/friends/curbow/star/retrospect/)). VisiCalc won because the screen *was* the model and recalculation was visible at once ([Bricklin](http://www.bricklin.com/history/saiidea.htm)). Power BI's on-object interaction moved formatting and field wells onto the visual itself after years of a side "format pane" ([Microsoft Learn](https://learn.microsoft.com/power-bi/create-reports/power-bi-on-object-interaction)). For Kalq this means a click on an axis, legend or mark should edit that element. Today you edit a dropdown somewhere else.

**P2. Every gesture is a query, and the system should pick the picture.** Polaris, the paper behind Tableau, showed that dragging fields onto shelves can compile into both a relational query *and* a graphical specification through one algebra ([Stolte, Tang, Hanrahan 2002](https://graphics.stanford.edu/papers/polaris/)). Mackinlay's APT (1986) ranked encodings by perceptual effectiveness, with position above length, above angle, above colour ([doi:10.1145/22949.22950](https://doi.org/10.1145/22949.22950)). *Show Me* (2007) made that ranking a one-click product feature ([doi:10.1109/TVCG.2007.70594](https://doi.org/10.1109/TVCG.2007.70594)). Voyager and Draco generalised it into recommendation over partial specifications ([Voyager](https://idl.uw.edu/papers/voyager), [Voyager 2](https://idl.uw.edu/papers/voyager2), [Draco](https://idl.uw.edu/draco)). Draco encodes design knowledge as weighted constraints that are *learned from perception experiments*, which makes it a principled default engine. Lux brought the same idea to "always-on" dataframe previews ([lux-org/lux](https://github.com/lux-org/lux)).

**P3. Tight coupling and sub-100 ms feedback make exploration feel like thinking.** Ahlberg and Shneiderman's dynamic queries and starfield displays showed that sliders updating a scatterplot continuously change how people explore ([CHI '94](https://doi.org/10.1145/191666.191775)). The mantra "overview first, zoom and filter, then details-on-demand" still organises the field ([Shneiderman 1996](https://www.cs.umd.edu/~ben/papers/Shneiderman1996eyes.pdf)). Nielsen's limits are 0.1 s for "instant", 1 s for "flow" and 10 s for "attention" ([NN/g](https://www.nngroup.com/articles/response-times-3-important-limits/)). Superhuman built a whole brand on a 100 ms rule plus keyboard-first input ([Superhuman blog](https://blog.superhuman.com/superhuman-is-built-for-speed/)). Kalq's DuckDB core is fast enough to *deliver* this, and speed is AGENTS.md rule 4, so the UI should make speed visible: optimistic updates, timing chips and no spinners under 300 ms.

**P4. Discoverable at first, fast with practice: one path that gets faster.** The Lotus 1-2-3 `/` menu taught a whole generation, because the menu *was* the shortcut: you typed `/FS` once you knew it. Jensen Harris's series on the Office 2007 ribbon documents why: Office had about 1,500 commands, and users asked for features that already existed. The fix was results-oriented galleries with live preview ([Jensen Harris blog](https://learn.microsoft.com/en-us/archive/blogs/jensenh/), ["The Why of the New UI"](https://learn.microsoft.com/id-id/archive/blogs/jensenh/the-why-of-the-new-ui-part-1)). Modern command palettes, from Raycast and Linear to Superhuman's `Cmd+K`, combine both approaches. Every palette row shows its shortcut, so the palette teaches the keyboard ([Superhuman help](https://help.superhuman.com/article/478-superhuman-command)).

**P5. Name things semantically, not by coordinates.** Lotus Improv (NeXT, 1991) separated data, categories (dimensions) and formulas. Its formulas used names rather than cell addresses and were listed below the sheet ([Wikipedia](https://en.wikipedia.org/wiki/Lotus_Improv), [NeXTWorld 1991](https://simson.net/clips/1991/1991.NextWorld.Improv.pdf)). Apple Numbers' free-form canvas of small named tables inherited this approach. Kalq's structured refs (`wdi[value]`) and model diagram already lean this way, and the UI should lean all the way in.

**P6. Maximise data-ink and let the data be the brightest thing on screen.** Tufte's data-ink ratio and his push to erase non-data ink ([*VDQI*](https://www.edwardtufte.com/book/the-visual-display-of-quantitative-information/)) apply here. So does Bertin's account of the retinal variables: position, size, value, texture, colour, orientation and shape, each suited to different data types ([*Semiology of Graphics*](https://www.esri.com/en-us/esri-press/browse/semiology-of-graphics-diagrams-networks-maps)). Wilkinson's *Grammar of Graphics* ([Springer](https://link.springer.com/book/10.1007/0-387-28695-0)), and Vega-Lite after it ([paper](https://idl.uw.edu/papers/vega-lite)), turned those ideas into composable specifications. Observable Plot shows what *good defaults* look like: quiet axes, no chart junk, and labels placed directly on the data ([Observable Plot](https://observablehq.com/plot/)).

**P7. Colour is a perceptual instrument, not decoration.** Use ColorBrewer's sequential, diverging and qualitative classes ([colorbrewer2.org](https://colorbrewer2.org)). Use perceptually uniform colour maps such as viridis and magma, which stay legible in greyscale and for colour-vision deficiency (CVD) ([BIDS colormap](https://bids.github.io/colormap/)). Generate themes in OKLCH/LCH, where equal lightness looks equally light. Linear rebuilt its theme generator on LCH, cutting 98 variables to three inputs: base, accent and contrast ([Linear](https://linear.app/now/how-we-redesigned-the-linear-ui)). See also Evil Martians on OKLCH in CSS ([article](https://evilmartians.com/chronicles/oklch-in-css-why-quit-rgb-hsl)). Radix Colors' 12-step scales assign a job to each step: steps 1–2 for backgrounds, 3–5 for components, 6–8 for borders, 9–10 for solids and 11–12 for text ([Radix](https://www.radix-ui.com/colors)). Carbon ships tested categorical sequences for data visualisation ([Carbon](https://carbondesignsystem.com/data-visualization/color-palettes/)).

**P8. Numbers need typography of their own.** Use tabular figures (`font-variant-numeric: tabular-nums`, [MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/font-variant-numeric)), right alignment, consistent precision per column, and compact notation for magnitude. Inter and similar UI faces ship `tnum`, slashed zero and case-sensitive forms ([Inter](https://rsms.me/inter/)).

**P9. Program by example, and show the program.** Flash Fill showed that people will accept generated programs if they can see the examples behave ([Gulwani, MSR](https://www.microsoft.com/en-us/research/publication/automating-string-processing-spreadsheets-using-input-output-example-projects/)). Wrangler's "predictive interaction" suggests a transform from the user's selection ([Kandel et al. 2011](https://idl.uw.edu/papers/wrangler)). Data Formulator separates *intent* (concepts bound to channels) from *transformation* (AI-generated code) and keeps a "data thread" of history ([DF1](https://www.microsoft.com/en-us/research/publication/data-formulator-ai-powered-concept-driven-visualization-authoring/), [DF2](https://www.microsoft.com/en-us/research/publication/data-formulator-2-iteratively-creating-rich-visualizations-with-ai/), [GitHub](https://github.com/microsoft/data-formulator)). Kalq's promise that "every GUI action is code" (A-competitive-matrix §3) is the same principle.

**P10. Accessibility is structure, not alt text.** WCAG 2.2 adds focus-not-obscured (2.4.11), target size minimum of 24×24 px (2.5.8) and dragging alternatives (2.5.7) ([W3C](https://www.w3.org/TR/WCAG22/)). Grids should follow the ARIA grid pattern, with roving tabindex and arrow keys ([APG](https://www.w3.org/WAI/ARIA/apg/patterns/grid/)). Charts need a navigable structure. Olli turns a chart spec into a keyboard tree that runs from chart, to axes, to bins, to points, with descriptions at several levels ([Olli, MIT](https://vis.mit.edu/pubs/olli)). Highcharts exposes series as landmarks, supports point-by-point keyboard navigation and offers sonification ([Highcharts a11y](https://highcharts.com/docs/accessibility/accessibility-module)).

**P11. Perceived performance is designed.** Skeletons that match the final layout, optimistic UI, progressive rendering (counts first, then rows, then charts) and motion that *explains* change are what make an app feel fast. Heer and Shneiderman's taxonomy of interactive dynamics is a checklist of what analysts expect to be instant ([ACM Queue](https://queue.acm.org/detail.cfm?id=2146416)). Respect `prefers-reduced-motion`.

**P12. Small, consistent, honest.** One vocabulary, one type scale and no invented semantics. The grid must never invent a US-dollar unit. Trust is a visual property: a beautiful chart with a wrong title is worse than an ugly correct one.

---

## 2. Landscape of standout interactions

| # | Interaction | Tool | Why it matters for Kalq | Source |
|---|---|---|---|---|
| 1 | Shelves compile to query plus graphic | Tableau (Polaris/VizQL) | Kalq's builder already emits a spec; the shelves should *be* the spec | [Polaris](https://graphics.stanford.edu/papers/polaris/) |
| 2 | *Show Me* gallery greys out invalid chart types and highlights the best one | Tableau | Replaces a chart-type picker that has no opinion | [Show Me](https://doi.org/10.1109/TVCG.2007.70594) |
| 3 | Dynamic query sliders over a starfield | Spotfire / HCIL | Brushing and filtering at 60 fps over DuckDB aggregates | [Ahlberg & Shneiderman](https://doi.org/10.1145/191666.191775) |
| 4 | Graph Builder drop zones: drop on the axis, the group area or the legend | JMP | Drop targets *on the canvas* rather than in a form | [JMP](https://www.jmp.com/) |
| 5 | Linked brushing across all open plots | Data Desk (Velleman) | Cross-filtering between the Table, charts and dashboards | [Data Desk](https://en.wikipedia.org/wiki/Data_Desk) |
| 6 | Related views and wildcard enumeration | Voyager 2 | Suggests "what to look at next" from the current chart | [Voyager 2](https://idl.uw.edu/papers/voyager2) |
| 7 | Constraint-based chart linting and ranking | Draco | Explains *why* a default was chosen, and catches bad encodings | [Draco](https://idl.uw.edu/draco) |
| 8 | Always-on visual previews of a dataframe | Lux | Every table opens with a strip of charts | [Lux](https://github.com/lux-org/lux) |
| 9 | Concept shelf plus a "data thread" of chart history | Data Formulator 2 | Lets people bind fields that do not exist yet (for example "growth %") and let AI or SQL derive them | [DF2](https://www.microsoft.com/en-us/research/publication/data-formulator-2-iteratively-creating-rich-visualizations-with-ai/) |
| 10 | Infinite canvas of SQL and visual cells with an automatic DAG | Count | Kalq's notebook plus dashboards could share one spatial canvas | [Count canvas](https://count.co/product/canvas) |
| 11 | No-code chart and pivot cells that output dataframes; brush selection becomes a downstream filter | Hex | A chart selection becomes a new table or view | [Hex chart cells](https://learn.hex.tech/docs/explore-data/cells/visualization-cells/chart-cells) |
| 12 | WebGL grid (PixiJS, MSDF text, batched draw calls) | Quadratic | Path to smooth pan and zoom over millions of cells | [Quadratic blog](https://www.quadratichq.com/blog/building-a-high-performance-spreadsheet-renderer-why-we-chose-webgl-over-html) |
| 13 | Canvas data grid with smooth scroll and no paging | Glide Data Grid / FINOS Perspective | Removes "← Prev / Next →" from a "virtual" grid | [Glide](https://github.com/glideapps/glide-data-grid), [Perspective](https://perspective.finos.org) |
| 14 | On-object formatting and build-a-visual on the canvas | Power BI | Click a legend to edit the legend | [MS Learn](https://learn.microsoft.com/power-bi/create-reports/power-bi-on-object-interaction) |
| 15 | Ribbon galleries with live preview on hover | Office 2007 | Hovering a chart type, palette or format previews it before commit | [Jensen Harris](https://learn.microsoft.com/en-us/archive/blogs/jensenh/) |
| 16 | `/` menu as both a learning tool and a shortcut | Lotus 1-2-3, Notion slash commands | A `/` command inside the formula bar, notebook and dashboard | [Lotus 1-2-3](https://en.wikipedia.org/wiki/Lotus_1-2-3) |
| 17 | `Cmd+K` palette with shortcuts in every row; `G then X` navigation chords | Linear, Superhuman, Raycast | Kalq has a palette (`js/palette.js`) but no chords and few shortcut hints | [Superhuman](https://blog.superhuman.com/superhuman-is-built-for-speed/), [Raycast](https://www.raycast.com) |
| 18 | Three-input LCH theme generator | Linear | One accent, one base and one contrast value give light, dark and high-contrast themes | [Linear](https://linear.app/now/how-we-redesigned-the-linear-ui) |
| 19 | Multiplayer cursors and presence | Figma | Later: a shared session over the MCP server | [Figma blog](https://www.figma.com/blog/how-figmas-multiplayer-technology-works/) |
| 20 | Flash Fill: type two examples, get a column | Excel | A "Clean by example" mode in the Clean tab | [MSR](https://www.microsoft.com/en-us/research/publication/automating-string-processing-spreadsheets-using-input-output-example-projects/) |
| 21 | Predictive transforms suggested from a selection | Wrangler / Trifacta | Selecting cell text proposes split, extract or replace | [Wrangler](https://idl.uw.edu/papers/wrangler) |
| 22 | Free-form canvas of small named tables and charts | Apple Numbers, Lotus Improv | A dashboard page as a document, not a grid of identical cards | [Improv](https://en.wikipedia.org/wiki/Lotus_Improv) |
| 23 | Animated bubble chart that tells a story with a play axis | Gapminder Trendalyzer | Kalq already has bar races; Gapminder adds trails, pause and scrubbing | [Gapminder](https://www.gapminder.org/tools/) |
| 24 | Keyboard-navigable chart tree for screen readers | Olli | Generate it from the Kalq viz spec, which is a natural fit | [Olli](https://vis.mit.edu/pubs/olli) |
| 25 | Series landmarks, point navigation and sonification | Highcharts | Point navigation and an "audio sparkline" on charts | [Highcharts](https://highcharts.com/docs/accessibility/accessibility-module-feature-overview) |
| 26 | Live-editable cards and stacks anyone can author | HyperCard | Inspiration for "story pages" built from saved charts | [HyperCard](https://en.wikipedia.org/wiki/HyperCard) |
| 27 | Everything inspectable and live (an "inspect any object" ethos) | Smalltalk-80 / NeXT Interface Builder | Clicking a mark shows its row, its SQL and its spec | [Kay, *Early History of Smalltalk*](https://worrydream.com/EarlyHistoryOfSmalltalk/) |

---

## 3. Critique of Kalq Studio today

`styles.css` has real tokens: `light-dark()` surfaces, a type scale from 12 to 24 px, a 4 px spacing grid, `--focus-ring`, `--dur: 160ms`, and AA-checked text colours. The grid uses tabular numbers and right alignment (`styles.css:213`). There is a command palette (`js/palette.js`), an import drop zone, skeletons (`js/grid.js:157`, `js/dash-tiles.js:150`), confirmation and undo on delete, and `aria` labels in 26 JS files. The problems are **craft, trust and the lack of opinion**, not missing infrastructure.

### 3.1 Trust and state bugs

- **Invented currency:** the grid labels unitless `sales` values as USD. Formatting suggestions come from `js/format.js` and `js/api.js` `formatWith`. Never infer currency from a name alone.
- **Stale state across charts.** Clear keeps the Y aggregation and destroys ridgeline groups; custom ECharts inherits hidden aggregations; Clear leaves story text and annotations behind. Suggested charts persist after a table change. The title and save name persist after a source change. The root cause is visible in `js/charts.js:29` `emptyState()` and `:890`: chart state is one mutable bag `this.s`. Some UI pieces reset it and others do not.
- **Silent wrong answers.** `Category="YES"` returns 0 with no warning, and "average by region" suggests `COUNT(Region)`.
- **Animation controls:** dashboard animations have no play, pause or step controls. The bar-race "Time" prompt stays visible after a Time field is assigned.
- **Undisclosed sampling:** the 3D view samples 5,000 of 6,087 points and points to a `max_marks` setting that is not exposed anywhere.
- **Chart accessibility:** the chart preview exposes no semantics to assistive technology.

### 3.2 What I saw on screen (world-economy project, 1440×900)

1. **Grid number craft.** The fixed-width `value` column cuts off large numbers with an ellipsis. `formatDisplayNumber` in `js/format.js` has no compact notation and columns do not auto-size to content. `country` also truncates to "Africa Eastern …", although there is horizontal room to spare on the right.
2. **Paging in a virtual grid.** The grid header contains Previous and Next controls (`index.html:194`, `js/grid.js` `PAGE_SIZE = 200`). The grid virtualises rows but still asks a human to page.
3. **Three type vocabularies.** The grid header badges say `str / int / num`, the chart builder field list says `text / int / num`, and the Model diagram says `varchar / integer / double`. Pick one, with icons as well as words.
4. **The sidebar spends its best real estate on import.** A permanent dashed "Drop a file to import" box sits at the top of the sidebar even when a project with four tables and 67 charts is open. Below it, a "Plugins" section contains only a button labelled "Plugins". Saved charts appear as raw snake_case identifiers (`gdp_rank_race`, `development_bubble`) with identical generic icons.
5. **The chart builder is a form.** Channels are `<select>` dropdowns labelled "Field…" (`js/chart-panels.js`, `js/charts.js:117-147`). The empty canvas says "Pick fields for X and Y to preview a chart" in small grey text inside a 600 px blank card, with no suggestions and no thumbnails. The save field's placeholder reads "Save as: letters, digits, _ or - (e.g. revenue_by_region)", which pushes an identifier rule onto the user before they have made anything. "Style / Story / Export" are low-contrast text buttons.
6. **The default dashboard shows rendering defects.** On "The changing weight of economies", the subtitle renders twice: once as an ECharts subtext and once in the card. It overlaps the card's refresh and download icons. The bar race's first frame shows a y-axis of decimal values with no bars visible. On "Income, longevity and population", the size-legend `visualMap` overlaps the source note. The legend paginates ("1/4") with a truncated "Middle East, North Africa, Afghanis…". Choropleth legends float as a bucket-shaped gradient fragment in the bottom-left. Legends can still overlap y-axis titles in dashboard cards. The layout fix-ups live in `js/chart-fix.js` and the server option builder in `crates/viz/src/echarts.rs`.
7. **The Model diagram has no opinion.** It shows "19 tables · 0 relationships" even though `iso3`/`iso2` appear in every table with a key icon. Tables sit in a uniform grid instead of a star shape around the facts. The good parts are the minimap, the "Suggest relationships" button and the drag-to-relate hint.
8. **Developer jargon in errors.** Opening the bare URL without `?token=` shows two red toasts: "missing or invalid x-kalq-token header". A first-time user who loses the token, for example after copying the URL, gets this instead of "This session link has expired — reopen Kalq Studio from the terminal."
9. **The colour defaults are mixed.** The default categorical palette in `crates/viz/src/spec.rs:399-403` ("editorial", muted) is tasteful. Okabe-Ito is available but is not the default, and the palette has not been CVD-validated. The **continuous default** in `crates/viz/src/echarts.rs:521` and `:1538` is a hand-picked rainbow (blue → green → amber → rose), which is not perceptually ordered. Several sequential ramps are two-stop light-blue to dark-blue ramps (`#e0edf3`→`#315f85`), and they wash out in dark mode. ECharts chart text uses fixed hex values (`echarts.rs:2156`) rather than the CSS tokens.
10. **Typography is generic.** The type stack starts with `ui-sans-serif`, and charts use ECharts defaults (12 px, `chart-fix.js:41`). Nothing about the type says "Kalq". The UI uses seven text sizes (11–20 px), and 11 px metadata still appears.
11. **Motion is thin.** `prefers-reduced-motion` handling exists in only four CSS files and is missing from `builder.css` and `formulas.css`. There are no view transitions between tabs, and charts snap rather than morph when the encoding changes.
12. **Six flat tabs with no task flow.** Table, Notebook, Chart builder, Dashboard, Clean and Model are peers (`index.html:93-110`). The `Cmd+1–6` shortcuts exist (`js/app.js:1222`) but are not shown on the tabs. Clean appears both as a tab and as a "Clean data" button.

### 3.3 Diagnosis

The interface feels like competent scaffolding: correct tokens, no point of view. Why someone *would* pay (Tableau, Hex, Linear) comes down to three things Kalq lacks. First, **opinionated defaults**: the first chart is already good. Second, **on-canvas manipulation**. Third, **a few signature moments** people tell others about. Chart state bugs drag every rubric line down, because a critic cannot score "beauty" on a chart whose title belongs to another table.

---

## 4. Ranked Kalq backlog

Ratings: **Impact** and **Effort** are each S, M or L. The rank is global (1 = do first). The tag shows the group: **B** for Beauty, **E** for Ease, **P** for Power-user, **N** for Novel visuals.

### Beauty

| Rank | Item | UX sketch | Files likely touched | Impact | Effort |
|---|---|---|---|---|---|
| 2 | **B1. Number typography pass** | Compact notation per column (1.36 T, 952 k), chosen from the column's magnitude range. A full value in the tooltip and status bar. Auto-size columns from a 200-row sample with a 320 px cap. One precision per column. Unit chips only when the user has set them, so no inferred USD. | `js/format.js`, `js/grid.js`, `js/api.js`, `styles.css` | L | S |
| 5 | **B2. Chart theme from CSS tokens** | ECharts theme JSON is generated from the `:root` tokens: text, gridline at about 40% of label contrast, axis colours and font. Charts follow light and dark mode and the brand typeface. Direct labels replace legends when there are 6 series or fewer. The y-axis title sits horizontally at the top-left (Observable Plot style). | `crates/viz/src/echarts.rs`, `js/chart-fix.js`, `js/charts.js`, `styles.css` | L | M |
| 6 | **B3. Perceptual colour system** | Replace the rainbow continuous default (`echarts.rs:521,1538`) with viridis or a single-hue OKLCH ramp. Diverging = ColorBrewer RdBu, re-tuned in OKLCH, centred on 0 or the mean. Make the categorical default a CVD-checked 8-colour set, validated in CI against deuteranopia, protanopia and tritanopia simulations. Add a dark-mode-specific sequential ramp. | `crates/viz/src/spec.rs`, `crates/viz/src/echarts.rs`, `crates/viz/tests` | L | M |
| 9 | **B4. Dashboard card polish** | One title and one subtitle, rendered by the card and never by ECharts. Card actions appear on hover or focus in the top-right and never overlap content. Legends sit inside a reserved band. The source note becomes a footer row. Card titles come from chart titles, with snake_case names hidden. Choropleth legends use a horizontal stepped scale under the map. | `js/dashboard.js`, `js/dash-tiles.js`, `dashboards.css`, `js/chart-fix.js` | M | S |
| 14 | **B5. Type and density system** | Adopt Inter (self-hosted, OFL), with `tnum`, `ss01` and `cv11` enabled. Use a two-step density toggle: Comfortable has 32 px rows and Compact has 24 px. Raise the minimum text size to 12 px. Unify the type vocabulary as icon plus word (Aa Text, # Number, 📅 Date, ◐ Bool) across the grid, builder and Model. | `styles.css`, `index.html`, `js/grid.js`, `js/charts.js`, `js/model.js` | M | M |

### Ease

| Rank | Item | UX sketch | Files likely touched | Impact | Effort |
|---|---|---|---|---|---|
| 1 | **E1. Chart state as an immutable spec, with a visible pipeline** | Replace the mutable `this.s` with a spec object. Source change, Clear and mark change produce a *new* spec from `emptyState()` plus explicitly carried fields. A small "Pipeline" strip above the preview lists the source, filters, aggregation, sampling ("5,000 of 6,087 points · Show all") and story. Each item has an ×. This prevents stale chart settings and exposes `max_marks`. | `js/charts.js`, `js/chart-panels.js`, `js/chartdata.js`, `js/suggest.js` | L | M |
| 3 | **E2. First-run "Show Me" strip** | On import or table select, show a row of 4–6 live thumbnail charts chosen by Draco-style rules (time → line, category × measure → sorted bar, two measures → scatter, geography → map). There is also one "headline number" card. One click opens the chart in the builder, already titled. This replaces the blank "Pick fields" state. | `js/suggest.js`, `js/charts.js`, `js/app.js`, `crates/viz/src/spec.rs` (ranking), `builder.css` | L | M |
| 4 | **E3. Honest formula feedback** | When a filter literal matches no rows, show an inline amber chip: "No rows where Category = "YES". Values: Category 1, Category 2 …". Natural-language suggestions keep the requested operation and grouping ("average by region" → `AVERAGEIFS` or a grouped result table). Wrong-arity errors read "DISCOUNT takes 2 arguments, got 3". | `js/formula-editor.js`, `js/criteria.js`, `crates/formula` | L | M |
| 7 | **E4. Drag-to-canvas builder** | Fields can be dropped directly onto the x-axis, the y-axis, the legend area or the plot area, which goes to colour, as in JMP Graph Builder. Hovering a chart type in the mark menu shows a live preview (ribbon galleries). Invalid marks are greyed out with a reason. The selects remain as the keyboard and a11y path (WCAG 2.5.7). | `js/charts.js`, `js/chart-panels.js`, `builder.css` | L | L |
| 8 | **E5. Save without identifiers** | The chart autosaves under its title. The slug is derived silently, and "Rename" is available in the overflow menu. The regex placeholder goes away. The sidebar lists saved charts by title, with a mark-type glyph and a tiny sparkline thumbnail. | `js/charts.js`, `js/app.js`, `index.html` | M | S |
| 11 | **E6. Restore working context and humane errors** | Reload restores the last tab, table, scroll position and in-progress chart, plus a "Recent" list. The token error becomes a full-page "Session link expired" with the CLI command to copy. Toasts never show header names. | `js/app.js`, `js/api.js`, `js/ui.js` | M | S |
| 13 | **E7. Contextual sidebar** | Collapse the import zone into a "+ Add data" button once any table exists, with drag-and-drop still active over the whole window. Merge Plugins into the palette and settings. Group the sidebar as Data (tables and views), Analyses (charts and notebooks) and Dashboards. | `index.html`, `styles.css`, `js/app.js`, `js/plugins.js` | M | S |
| 16 | **E8. Model auto-relate and star layout** | On open, run "Suggest relationships" silently and show proposed edges as dashed lines with "Accept all (14)". Lay out facts in the centre and dimensions around them. Views collapse into a "19 views" group. | `js/model.js`, `js/model-layout.js`, `model.css` | M | M |

### Power-user

| Rank | Item | UX sketch | Files likely touched | Impact | Effort |
|---|---|---|---|---|---|
| 10 | **P1. Scroll the whole table** | Remove Prev/Next. Make the scroll height virtual, with the scroll position mapped to an offset and pages fetched on demand ahead of the viewport. Show a row-position scrubber with tick labels such as "row 480,000". Jump with `Cmd+G` → row number. | `js/grid.js`, `index.html`, `styles.css` | L | M |
| 12 | **P2. Palette upgrade: shortcuts, chords, actions on selection** | Every palette row shows its shortcut. Add `G T / G C / G D` navigation chords (Linear style) and number keys on the tab labels. Selection-aware commands: with a column selected, `Cmd+K` → "Chart value by year", "Filter…", "Format as %". Add recent commands and `>` to run SQL. | `js/palette.js`, `js/app.js`, `js/help.js` | M | S |
| 15 | **P3. Slash commands everywhere** | `/` in the formula bar, the notebook and dashboard edit mode opens an inline menu ("/chart", "/kpi", "/filter", "/sql") in the Lotus and Notion style. Typing narrows it, Enter inserts. | `js/formula-editor.js`, `js/notebook.js`, `js/dash-app.js` | M | M |
| 17 | **P4. Click-to-inspect anything** | `Alt+click` on any mark, cell or KPI opens an inspector showing the underlying rows, the generated SQL, the viz-spec YAML and "Copy CLI command". This reinforces the "every GUI action is code" differentiator. | `js/charts.js`, `js/dash-tiles.js`, `js/grid.js`, `js/popover.js` | M | M |
| 19 | **P5. Visible speed** | A latency chip in the status bar showing row count and query time. Optimistic updates for sort and filter. Skeletons only after 300 ms. A "Speed" HUD toggle for demos. | `js/api.js`, `js/grid.js`, `styles.css` | S | S |

### Novel visuals

| Rank | Item | UX sketch | Files likely touched | Impact | Effort |
|---|---|---|---|---|---|
| 18 | **N1. Column sparkline headers** | Each grid header carries a 24 px micro-histogram or category bar, with the null share shown as a hatched sliver. Brushing a histogram filters the column (dynamic queries). This exists in Clean (`clean-profile.js`), so promote it to the main grid. | `js/grid.js`, `js/clean-profile.js`, `styles.css` | L | M |
| 20 | **N2. Morphing transitions** | When a user changes the encoding or mark, the chart animates from the old marks to the new ones (ECharts `universalTransition`, keyed by group) in 300 ms, or instantly under reduced motion. Bar ↔ pie ↔ treemap and scatter ↔ binned heatmap ("Chart this" transitions). | `crates/viz/src/echarts.rs`, `js/charts.js` | M | S |
| 21 | **N3. Accessible chart tree plus sonification** | Generate an Olli-style keyboard tree from the Kalq spec: chart, then axes, then groups, then points. It includes summary sentences ("value rises 4× from 1990 to 2024; max in 2024") and an optional audio sparkline. This improves chart accessibility and is a story no BI competitor tells well. | `js/charts.js` (new `chart-a11y.js`), `crates/viz` (summary stats) | M | M |
| 22 | **N4. Gapminder-grade playback** | One playback component shared by the builder and dashboards. Big translucent year watermark, mark trails on hover, a scrubbable timeline, and controls for speed and loop. It exports MP4/GIF via the CLI. | `js/chart-marks.js`, `js/dash-tiles.js`, `crates/viz/src/echarts.rs` | M | M |
| 23 | **N5. Responsive small multiples and calendar wrap** | Facets keep a minimum panel size of 160×120 and scroll past it. Shared axes are drawn once. Ridgeline labels go on the left in sorted order. Multi-year calendars wrap one year per row. | `crates/viz/src/echarts.rs`, `js/chart-fix.js` | M | M |
| 24 | **N6. Canvas mode for dashboards** | An optional free-form page (in the Numbers and Count style) where charts, KPI numbers, text and arrows can be placed and annotated, alongside the tile grid. Arrows can point at marks and stay anchored to data coordinates. | `js/dash-grid.js`, `js/dash-app.js`, `dashboards.css` | M | L |

**Top 10 in order:** E1 chart spec and pipeline · B1 number typography · E2 Show Me strip · E3 honest formula feedback · B2 token-driven chart theme · B3 perceptual colour · E4 drag-to-canvas builder · E5 save without identifiers · B4 dashboard card polish · P1 scroll the whole table.

---

## 5. Proposed visual design direction: "Instrument"

**Concept.** Kalq should look like a precision instrument, in the spirit of a good oscilloscope or a Braun calculator rather than a SaaS marketing page. Surfaces are calm and nearly neutral, and **the data is the only saturated thing on screen**. One signal colour marks interaction. Numbers get beautiful typography.

### 5.1 Palette tokens (OKLCH, generated from three inputs like Linear's)

Inputs: `--base-hue: 255` (a cool slate), `--accent-hue: 265` (indigo), and `--contrast: 1.0`, which goes to 1.3 for high contrast.

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` | `oklch(98.5% 0.003 255)` | `oklch(16% 0.008 255)` | app canvas |
| `--surface` | `oklch(100% 0 0)` | `oklch(20% 0.010 255)` | cards, grid |
| `--surface-2` | `oklch(96.5% 0.005 255)` | `oklch(24% 0.012 255)` | headers, wells |
| `--border` | `oklch(91% 0.006 255)` | `oklch(30% 0.012 255)` | hairlines |
| `--text` | `oklch(22% 0.02 255)` | `oklch(94% 0.008 255)` | primary text |
| `--text-muted` | `oklch(45% 0.02 255)` | `oklch(72% 0.015 255)` | secondary (AA) |
| `--accent` | `oklch(52% 0.19 265)` | `oklch(72% 0.14 265)` | focus, selection, primary |
| `--signal` | `oklch(70% 0.17 55)` | `oklch(78% 0.15 55)` | "live" and speed accents only (amber) |
| `--pos` / `--neg` | `oklch(55% 0.13 160)` / `oklch(55% 0.17 25)` | `oklch(75% 0.13 160)` / `oklch(72% 0.15 25)` | deltas, never for categories |

**Data palettes.** *Categorical (8):* OKLCH hues spaced about 45° apart, with lightness held at 62–68% (light mode) and 72–78% (dark mode) and chroma at 0.12–0.15. CVD separation (ΔE2000 ≥ 15 under deuteranopia simulation) is checked in `crates/viz/tests`. Okabe-Ito stays available as "colourblind-max". *Sequential:* viridis by default, plus a single-hue OKLCH ramp from L 95%→35% at the accent hue. *Diverging:* OKLCH re-tune of RdBu with a neutral midpoint at `--surface-2`. Gridlines use `--border` and axis labels use `--text-muted`, so ink goes to the data.

Implement with `light-dark()` as `styles.css` already does. Keep hex fallbacks for the exported HTML. Emit the same tokens into the ECharts theme server-side (B2).

### 5.2 Type scale

- **Face:** Inter (UI and numbers; `font-feature-settings: "tnum","cv11","ss01"`) plus JetBrains Mono or `ui-monospace` for formulas and SQL. Both use permissive licences, OFL and Apache-2.0 compatible bundling. Self-host them; do not call a CDN.
- **Scale (1.2 ratio, 4 px baseline):** 12 for meta and badges · 13 for the default UI and grid · 14 for controls · 16 for section titles · 20 for panel titles · 28 for KPI values · 44 for the hero KPI and play watermark. Weights: 400, 500 and 600 only. KPI numerals use 600 with −1% tracking.
- **Numbers:** tabular everywhere numbers appear in columns, with a proportional option for KPI heroes. Use compact notation with a thin space before the unit: `1.36 T`. Negative values use a true minus sign (U+2212).

### 5.3 Spacing and density

- 4 px base. Component padding steps are 4, 8, 12, 16 and 24. Dashboard gutters are 16, and page margins are 24, or 16 below 900 px.
- **Density modes:** Comfortable has a 32 px row and 32 px controls, which is today's default. Compact has 24 px rows, 28 px controls and 12 px grid text. Choose with `Cmd+Shift+D`, and remember the choice per user. Target sizes never drop below 24×24 (WCAG 2.5.8).
- Radii: 6 for controls, 10 for cards and 999 for chips. Shadows only on floating layers such as popovers, the palette and dragged tiles. Cards sit flat with a 1 px border.
- Motion: 120 ms for hover and press, 200 ms for panels, 300 ms for data morphs, all on `cubic-bezier(0.2,0,0,1)`. Everything is wrapped in `prefers-reduced-motion`.

### 5.4 Signature moments

1. **"The Drop" (first five minutes).** The user drags a CSV anywhere on the window. The whole canvas tints with the accent, and a row counter ticks up in large tabular numerals as DuckDB ingests (with the amber `--signal` on the timing). Then the **Show Me strip** (E2) fans in: five live thumbnails and one headline number. Each card fades in as its query returns, so the speed is *visible*. Time to a first good chart: one click.
2. **"Morph" (exploration feels physical).** Every encoding change animates marks from the old geometry to the new one, keyed by group. Bars become a stacked bar, a scatter collapses into a hex-bin heatmap, and a line splits into small multiples (N2 + N5). Combined with drag-to-axis (E4), building a chart feels like sculpting, not filling in a form. Under reduced motion it becomes an instant swap.
3. **"Under the hood" (trust and the open-source ethos).** `Alt+click` on any mark, cell or KPI flips the card over with a 3D card-flip of 200 ms. The back shows the exact rows, the SQL, the viz-spec YAML and the equivalent `kalq` CLI command, with a copy button (P4). No competitor makes "every GUI action is code" this tangible. It turns the reproducibility pitch from A-competitive-matrix §3 into a moment people screenshot.

### 5.5 What to stop doing

Stop using ECharts' default chrome, unit labels that the data does not carry, two titles per card, raw identifiers in the UI, 11 px text, rainbow continuous scales and paging buttons.

---

## Sources (beyond those linked inline)

- Competitive and visualisation research: `docs/research/A-competitive-matrix.md`, `docs/research/E-visualisation.md`.
- Count: [Bye bye notebooks, hello canvas](https://count.co/blog/bye-bye-notebooks-hello-canvas). Hex: [Introducing Explore](https://hex.tech/blog/introducing-explore/). Quadratic: [technology](https://www.quadratichq.com/technology).
- Linear: [How we redesigned the Linear UI (part II)](https://linear.app/blog/how-we-redesigned-the-linear-ui). Superhuman: [Performance metrics for blazingly fast web apps](https://blog.superhuman.com/performance-metrics-for-blazingly-fast-web-apps/).
- Olli: [arXiv 2307.08773](https://ar5iv.labs.arxiv.org/html/2307.08773). Highcharts: [sonification navigation](https://www.highcharts.com/docs/sonification/navigation). Fluent 2: [fluent2.microsoft.design](https://fluent2.microsoft.design/).
- Draco 2: [arXiv 2308.14247](https://ar5iv.labs.arxiv.org/html/2308.14247). Data Formulator 2: [arXiv 2408.16119](https://arxiv.org/html/2408.16119v1).
