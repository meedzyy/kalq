# CLI reference

Generated from debug binaries using `--help`. For numerical conventions and examples, see [Numerical analysis](../guide/analysis.md).

## Contents

- [`kalq`](#kalq)
- [`kalq init`](#kalq-init)
- [`kalq import`](#kalq-import)
- [`kalq table`](#kalq-table)
- [`kalq table create`](#kalq-table-create)
- [`kalq table calc`](#kalq-table-calc)
- [`kalq table calc list`](#kalq-table-calc-list)
- [`kalq table calc add`](#kalq-table-calc-add)
- [`kalq table calc rename`](#kalq-table-calc-rename)
- [`kalq table calc rm`](#kalq-table-calc-rm)
- [`kalq model`](#kalq-model)
- [`kalq model show`](#kalq-model-show)
- [`kalq model relate`](#kalq-model-relate)
- [`kalq model suggest`](#kalq-model-suggest)
- [`kalq model unrelate`](#kalq-model-unrelate)
- [`kalq model explain`](#kalq-model-explain)
- [`kalq model health`](#kalq-model-health)
- [`kalq clean`](#kalq-clean)
- [`kalq clean profile`](#kalq-clean-profile)
- [`kalq clean suggest`](#kalq-clean-suggest)
- [`kalq clean apply`](#kalq-clean-apply)
- [`kalq clean list`](#kalq-clean-list)
- [`kalq clean show`](#kalq-clean-show)
- [`kalq clean rm`](#kalq-clean-rm)
- [`kalq measure`](#kalq-measure)
- [`kalq measure list`](#kalq-measure-list)
- [`kalq measure add`](#kalq-measure-add)
- [`kalq measure rm`](#kalq-measure-rm)
- [`kalq measure eval`](#kalq-measure-eval)
- [`kalq tables`](#kalq-tables)
- [`kalq describe`](#kalq-describe)
- [`kalq head`](#kalq-head)
- [`kalq query`](#kalq-query)
- [`kalq eval`](#kalq-eval)
- [`kalq formula`](#kalq-formula)
- [`kalq formula list`](#kalq-formula-list)
- [`kalq formula describe`](#kalq-formula-describe)
- [`kalq formula validate`](#kalq-formula-validate)
- [`kalq formula suggest`](#kalq-formula-suggest)
- [`kalq formula saved`](#kalq-formula-saved)
- [`kalq formula remove`](#kalq-formula-remove)
- [`kalq formula explain`](#kalq-formula-explain)
- [`kalq analyze`](#kalq-analyze)
- [`kalq analyze pca`](#kalq-analyze-pca)
- [`kalq analyze svd`](#kalq-analyze-svd)
- [`kalq analyze fit-dist`](#kalq-analyze-fit-dist)
- [`kalq analyze omori`](#kalq-analyze-omori)
- [`kalq analyze bvalue`](#kalq-analyze-bvalue)
- [`kalq analyze bootstrap`](#kalq-analyze-bootstrap)
- [`kalq analyze permutation`](#kalq-analyze-permutation)
- [`kalq analyze empirical-product`](#kalq-analyze-empirical-product)
- [`kalq analyze integrate`](#kalq-analyze-integrate)
- [`kalq analyze forecast`](#kalq-analyze-forecast)
- [`kalq analyze trend`](#kalq-analyze-trend)
- [`kalq analyze column-profile-deep`](#kalq-analyze-column-profile-deep)
- [`kalq analyze decompose`](#kalq-analyze-decompose)
- [`kalq analyze anomalies`](#kalq-analyze-anomalies)
- [`kalq analyze goal-seek`](#kalq-analyze-goal-seek)
- [`kalq analyze data-table-1d`](#kalq-analyze-data-table-1d)
- [`kalq analyze data-table-2d`](#kalq-analyze-data-table-2d)
- [`kalq analyze tornado`](#kalq-analyze-tornado)
- [`kalq analyze key-drivers`](#kalq-analyze-key-drivers)
- [`kalq analyze stats`](#kalq-analyze-stats)
- [`kalq analyze stats describe`](#kalq-analyze-stats-describe)
- [`kalq analyze stats corr`](#kalq-analyze-stats-corr)
- [`kalq analyze stats regress`](#kalq-analyze-stats-regress)
- [`kalq analyze stats ttest`](#kalq-analyze-stats-ttest)
- [`kalq analyze stats anova`](#kalq-analyze-stats-anova)
- [`kalq analyze montecarlo`](#kalq-analyze-montecarlo)
- [`kalq analyze actuarial`](#kalq-analyze-actuarial)
- [`kalq analyze actuarial leecarter`](#kalq-analyze-actuarial-leecarter)
- [`kalq analyze actuarial lifetable`](#kalq-analyze-actuarial-lifetable)
- [`kalq analyze actuarial chainladder`](#kalq-analyze-actuarial-chainladder)
- [`kalq analyze actuarial mack`](#kalq-analyze-actuarial-mack)
- [`kalq analyze actuarial bf`](#kalq-analyze-actuarial-bf)
- [`kalq analyze actuarial capecod`](#kalq-analyze-actuarial-capecod)
- [`kalq analyze fit`](#kalq-analyze-fit)
- [`kalq chart`](#kalq-chart)
- [`kalq dashboard`](#kalq-dashboard)
- [`kalq dashboard list`](#kalq-dashboard-list)
- [`kalq dashboard show`](#kalq-dashboard-show)
- [`kalq dashboard render`](#kalq-dashboard-render)
- [`kalq dashboard export`](#kalq-dashboard-export)
- [`kalq export`](#kalq-export)
- [`kalq bundle`](#kalq-bundle)
- [`kalq verify-bundle`](#kalq-verify-bundle)
- [`kalq run`](#kalq-run)
- [`kalq kernels`](#kalq-kernels)
- [`kalq plugin`](#kalq-plugin)
- [`kalq plugin new`](#kalq-plugin-new)
- [`kalq plugin list`](#kalq-plugin-list)
- [`kalq plugin install`](#kalq-plugin-install)
- [`kalq plugin call`](#kalq-plugin-call)
- [`kalq mcp`](#kalq-mcp)
- [`kalq-mcp`](#kalq-mcp)
- [`kalq-studio`](#kalq-studio)

## `kalq`

```text
Speed-first, CLI-first data platform

Usage: kalq [OPTIONS] <COMMAND>

Commands:
  init           Create a project (project.yaml + data/)
  import         Register a CSV/Parquet/JSON/XLSX/... file or URL as a table
  table          Create tables and manage calculated columns
  model          Inspect and manage table relationships
  clean          Profile, suggest, and apply Power Query-style cleansing pipelines
  measure        Manage and evaluate first-class semantic measures (ADR-0007)
  tables         List tables
  describe       Show a table's schema and row count
  head           Show the first rows of a table
  query          Run SQL
  eval           Evaluate a formula (Excel or SQL syntax)
  formula        Manage saved formulas
  analyze        Statistics, Monte Carlo, actuarial and curve fitting
  chart          Build a chart (standalone HTML)
  dashboard      Render saved charts into one dashboard page
  export         Export a table or query result
  bundle         Write a checksummed project bundle (zip)
  verify-bundle  Verify a bundle's checksums
  run            Run code in a new interpreter (python, js, r, julia) with project tables as inputs
  kernels        List the available kernel languages and versions
  plugin         Sandboxed WASM plugins
  mcp            Run the MCP stdio server (execs kalq-mcp)
  help           Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
  -V, --version              Print version
```

## `kalq init`

```text
Create a project (project.yaml + data/)

Usage: kalq init [OPTIONS] [DIR]

Arguments:
  [DIR]  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --name <NAME>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq import`

```text
Register a CSV/Parquet/JSON/XLSX/... file or URL as a table

Usage: kalq import [OPTIONS] <PATH>

Arguments:
  <PATH>  

Options:
      --json                   Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --name <NAME>            
      --format <FORMAT>        
      --project <DIR>          Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>      Engine threads
      --memory-limit <SIZE>    Engine memory limit, e.g. 4GB
      --namespace <NAMESPACE>  File namespace (DuckDB schema) for the table
      --link                   Reference the file in place instead of copying into data/
  -q, --quiet                  Suppress notes and warnings
      --date-order <ORDER>     Order of text dates such as 03/04/2026: dmy (day-first), mdy (month-first), ymd, or auto (default: day-first unless a column is clearly month-first). Saved with the table; ISO yyyy-mm-dd always works [possible values: dmy, mdy, ymd, auto]
  -h, --help                   Print help
```

## `kalq table`

```text
Create tables and manage calculated columns

Usage: kalq table [OPTIONS] <COMMAND>

Commands:
  create  
  calc    
  help    Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq table create`

```text
Usage: kalq table create [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --from <FROM>          
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --sql <SQL>            
      --empty <EMPTY>        
      --threads <THREADS>    Engine threads
      --calc <CALC>          
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
      --where <FILTER>       
      --materialize          
  -h, --help                 Print help
```

## `kalq table calc`

```text
Usage: kalq table calc [OPTIONS] <COMMAND>

Commands:
  list    
  add     
  rename  
  rm      
  help    Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq table calc list`

```text
Usage: kalq table calc list [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq table calc add`

```text
Usage: kalq table calc add [OPTIONS] <TABLE> <NAME> <FORMULA>

Arguments:
  <TABLE>    
  <NAME>     
  <FORMULA>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq table calc rename`

```text
Usage: kalq table calc rename [OPTIONS] <TABLE> <NAME> <NEW_NAME>

Arguments:
  <TABLE>     
  <NAME>      
  <NEW_NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq table calc rm`

```text
Usage: kalq table calc rm [OPTIONS] <TABLE> <NAME>

Arguments:
  <TABLE>  
  <NAME>   

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model`

```text
Inspect and manage table relationships

Usage: kalq model [OPTIONS] <COMMAND>

Commands:
  show      
  relate    
  suggest   
  unrelate  
  explain   
  health    
  help      Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model show`

```text
Usage: kalq model show [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --mermaid              
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model relate`

```text
Usage: kalq model relate [OPTIONS] <FROM> <TO>

Arguments:
  <FROM>  
  <TO>    

Options:
      --both                 
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --one-to-one           
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --role <ROLE>          
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model suggest`

```text
Usage: kalq model suggest [OPTIONS]

Options:
      --accept-all
          
      --json
          Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --min-confidence <MIN_CONFIDENCE>
          [default: 0.9]
      --project <DIR>
          Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>
          Engine threads
      --memory-limit <SIZE>
          Engine memory limit, e.g. 4GB
  -q, --quiet
          Suppress notes and warnings
  -h, --help
          Print help
```

## `kalq model unrelate`

```text
Usage: kalq model unrelate [OPTIONS] <ID>

Arguments:
  <ID>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model explain`

```text
Usage: kalq model explain [OPTIONS] <FROM> <TO>

Arguments:
  <FROM>  
  <TO>    

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq model health`

```text
Usage: kalq model health [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean`

```text
Profile, suggest, and apply Power Query-style cleansing pipelines

Usage: kalq clean [OPTIONS] <COMMAND>

Commands:
  profile  Profile every column of a table (valid/empty/error %, patterns, issues)
  suggest  Suggest cleansing steps with row-impact counts
  apply    Apply JSON steps to a table and save as a cleaned query view (or materialized Parquet)
  list     List saved cleaned queries
  show     Show a saved cleaned query definition
  rm       Remove a saved cleaned query
  help     Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean profile`

```text
Profile every column of a table (valid/empty/error %, patterns, issues)

Usage: kalq clean profile [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --sample <SAMPLE>      
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean suggest`

```text
Suggest cleansing steps with row-impact counts

Usage: kalq clean suggest [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean apply`

```text
Apply JSON steps to a table and save as a cleaned query view (or materialized Parquet)

Usage: kalq clean apply [OPTIONS] --as <NAME> --step <STEPS> <TABLE>

Arguments:
  <TABLE>  

Options:
      --as <NAME>            Target query name
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --step <STEPS>         JSON step object (repeatable), e.g. --step '{"op":"trim","columns":["Region"]}'
      --materialize          Materialize to Parquet instead of a live SQL view
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean list`

```text
List saved cleaned queries

Usage: kalq clean list [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean show`

```text
Show a saved cleaned query definition

Usage: kalq clean show [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq clean rm`

```text
Remove a saved cleaned query

Usage: kalq clean rm [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq measure`

```text
Manage and evaluate first-class semantic measures (ADR-0007)

Usage: kalq measure [OPTIONS] <COMMAND>

Commands:
  list  List semantic measures defined in project.yaml
  add   Create or update a semantic measure
  rm    Remove a semantic measure
  eval  Evaluate a semantic measure (optionally with a SQL WHERE filter)
  help  Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq measure list`

```text
List semantic measures defined in project.yaml

Usage: kalq measure list [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq measure add`

```text
Create or update a semantic measure

Usage: kalq measure add [OPTIONS] --table <TABLE> --formula <FORMULA> <NAME>

Arguments:
  <NAME>  

Options:
      --json                       Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>              
      --formula <FORMULA>          
      --project <DIR>              Project directory (default: current directory, walking up to find project.yaml)
      --description <DESCRIPTION>  
      --threads <THREADS>          Engine threads
      --folder <FOLDER>            
      --memory-limit <SIZE>        Engine memory limit, e.g. 4GB
  -q, --quiet                      Suppress notes and warnings
  -h, --help                       Print help
```

## `kalq measure rm`

```text
Remove a semantic measure

Usage: kalq measure rm [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq measure eval`

```text
Evaluate a semantic measure (optionally with a SQL WHERE filter)

Usage: kalq measure eval [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --where <FILTER>       
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq tables`

```text
List tables

Usage: kalq tables [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq describe`

```text
Show a table's schema and row count

Usage: kalq describe [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq head`

```text
Show the first rows of a table

Usage: kalq head [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
  -n <N>                     [default: 20]
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq query`

```text
Run SQL

Usage: kalq query [OPTIONS] <SQL>

Arguments:
  <SQL>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --limit <LIMIT>        
      --out <OUT>            Write the full result to a file (.csv .parquet .json .xlsx ...)
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq eval`

```text
Evaluate a formula (Excel or SQL syntax)

Usage: kalq eval [OPTIONS] <FORMULA>

Arguments:
  <FORMULA>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --syntax <SYNTAX>      [default: excel]
      --show-sql             
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --save <NAME>          Persist into project.yaml (row formulas become columns of the `<table>__calc` view)
  -n, --limit <LIMIT>        Rows to print for row formulas [default: 20]
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula`

```text
Manage saved formulas

Usage: kalq formula [OPTIONS] <COMMAND>

Commands:
  list      
  describe  
  validate  
  suggest   
  saved     
  remove    
  explain   Explain a formula in plain English with IR spans and sample evaluation
  help      Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula list`

```text
Usage: kalq formula list [OPTIONS]

Options:
      --category <CATEGORY>  
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --markdown             
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula describe`

```text
Usage: kalq formula describe [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula validate`

```text
Usage: kalq formula validate [OPTIONS] <FORMULA>

Arguments:
  <FORMULA>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        [default: ""]
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula suggest`

```text
Usage: kalq formula suggest [OPTIONS] --table <TABLE> <TEXT>

Arguments:
  <TEXT>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula saved`

```text
Usage: kalq formula saved [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula remove`

```text
Usage: kalq formula remove [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq formula explain`

```text
Explain a formula in plain English with IR spans and sample evaluation

Usage: kalq formula explain [OPTIONS] <FORMULA>

Arguments:
  <FORMULA>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        [default: ""]
      --limit <LIMIT>        [default: 5]
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze`

```text
Statistics, Monte Carlo, actuarial and curve fitting

Usage: kalq analyze [OPTIONS] <COMMAND>

Commands:
  pca                  Centred PCA with sample explained variance and optional persisted scores
  svd                  Thin singular value decomposition of numeric columns
  fit-dist             Maximum likelihood fit: normal, exponential, gamma, Weibull or lognormal
  omori                Poisson-process Omori–Utsu fit on a specified event-time window
  bvalue               Aki Gutenberg–Richter b-value with completeness and bin correction
  bootstrap            Seeded paired bootstrap: mean, median, ratio or slope; percentile or BCa
  permutation          Seeded two-sided permutation test: mean, median, correlation or grouped slopes
  empirical-product    Empirical simulation of paired bootstrap slopes times observed predictor draws
  integrate            Adaptive Gauss–Kronrod quadrature (no project required)
  forecast             AutoETS or MSTL + AutoETS forecast with 80% and 95% prediction intervals
  trend                Fitted trend curve (linear, log, exp, poly2, power) with R² and p-values
  column-profile-deep  Deep numeric column profile (histogram, normality, outliers, AIC distribution fits)
  decompose            SQL decomposition tree ranking dimension splits by variance explained
  anomalies            Time-series anomaly detection (robust_z, iqr, stl_resid)
  goal-seek            Solve a formula for a target output using Brent's root finder
  data-table-1d        1-D what-if sensitivity table over a formula
  data-table-2d        2-D what-if sensitivity grid over a formula
  tornado              Tornado sensitivity chart (±% around a JSON baseline object)
  key-drivers          Rank numeric and categorical drivers of a target column
  stats                describe | corr | regress | ttest | anova
  montecarlo           Monte Carlo simulation
  actuarial            lifetable | chainladder | mack | bf | capecod
  fit                  Curve fit y ~ f(x)
  help                 Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze pca`

```text
Centred PCA with sample explained variance and optional persisted scores

Usage: kalq analyze pca [OPTIONS] --table <TABLE>

Options:
      --json                         Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>                
      --cols <COLS>                  
      --project <DIR>                Project directory (default: current directory, walking up to find project.yaml)
      --k <K>                        
      --threads <THREADS>            Engine threads
      --memory-limit <SIZE>          Engine memory limit, e.g. 4GB
      --scores-table <SCORES_TABLE>  
  -q, --quiet                        Suppress notes and warnings
  -h, --help                         Print help
```

## `kalq analyze svd`

```text
Thin singular value decomposition of numeric columns

Usage: kalq analyze svd [OPTIONS] --table <TABLE>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --cols <COLS>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze fit-dist`

```text
Maximum likelihood fit: normal, exponential, gamma, Weibull or lognormal

Usage: kalq analyze fit-dist [OPTIONS] --table <TABLE> --column <COLUMN> --distribution <DISTRIBUTION>

Options:
      --json                         Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>                
      --column <COLUMN>              
      --project <DIR>                Project directory (default: current directory, walking up to find project.yaml)
      --distribution <DISTRIBUTION>  
      --threads <THREADS>            Engine threads
      --memory-limit <SIZE>          Engine memory limit, e.g. 4GB
  -q, --quiet                        Suppress notes and warnings
  -h, --help                         Print help
```

## `kalq analyze omori`

```text
Poisson-process Omori–Utsu fit on a specified event-time window

Usage: kalq analyze omori [OPTIONS] --table <TABLE> --column <COLUMN> --to <TO>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --column <COLUMN>      
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --from <FROM>          [default: 0]
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --to <TO>              
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze bvalue`

```text
Aki Gutenberg–Richter b-value with completeness and bin correction

Usage: kalq analyze bvalue [OPTIONS] --table <TABLE> --column <COLUMN> --mc <MC>

Options:
      --json                   Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>          
      --column <COLUMN>        
      --project <DIR>          Project directory (default: current directory, walking up to find project.yaml)
      --mc <MC>                
      --threads <THREADS>      Engine threads
      --bin-width <BIN_WIDTH>  [default: 0]
      --memory-limit <SIZE>    Engine memory limit, e.g. 4GB
  -q, --quiet                  Suppress notes and warnings
  -h, --help                   Print help
```

## `kalq analyze bootstrap`

```text
Seeded paired bootstrap: mean, median, ratio or slope; percentile or BCa

Usage: kalq analyze bootstrap [OPTIONS] --table <TABLE> --column <COLUMN>

Options:
      --json                     Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>            
      --column <COLUMN>          
      --project <DIR>            Project directory (default: current directory, walking up to find project.yaml)
      --column2 <COLUMN2>        
      --threads <THREADS>        Engine threads
      --memory-limit <SIZE>      Engine memory limit, e.g. 4GB
      --statistic <STATISTIC>    [default: mean]
      --method <METHOD>          [default: percentile]
  -q, --quiet                    Suppress notes and warnings
      --n <N>                    [default: 10000]
      --confidence <CONFIDENCE>  [default: 0.95]
      --seed <SEED>              [default: 42]
  -h, --help                     Print help
```

## `kalq analyze permutation`

```text
Seeded two-sided permutation test: mean, median, correlation or grouped slopes

Usage: kalq analyze permutation [OPTIONS] --table <TABLE> --x <X> --y <Y>

Options:
      --json                   Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>          
      --project <DIR>          Project directory (default: current directory, walking up to find project.yaml)
      --x <X>                  
      --threads <THREADS>      Engine threads
      --y <Y>                  
      --memory-limit <SIZE>    Engine memory limit, e.g. 4GB
      --statistic <STATISTIC>  [default: mean]
      --group <GROUP>          
  -q, --quiet                  Suppress notes and warnings
      --n <N>                  [default: 10000]
      --seed <SEED>            [default: 42]
  -h, --help                   Print help
```

## `kalq analyze empirical-product`

```text
Empirical simulation of paired bootstrap slopes times observed predictor draws

Usage: kalq analyze empirical-product [OPTIONS] --table <TABLE> --x <X> --y <Y>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --x <X>                
      --threads <THREADS>    Engine threads
      --y <Y>                
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --n <N>                [default: 2000]
      --draws <DRAWS>        [default: 20000]
  -q, --quiet                Suppress notes and warnings
      --seed <SEED>          [default: 42]
  -h, --help                 Print help
```

## `kalq analyze integrate`

```text
Adaptive Gauss–Kronrod quadrature (no project required)

Usage: kalq analyze integrate [OPTIONS] --expr <EXPR> --from <FROM> --to <TO>

Options:
      --expr <EXPR>            
      --json                   Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --from <FROM>            
      --project <DIR>          Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>      Engine threads
      --to <TO>                
      --memory-limit <SIZE>    Engine memory limit, e.g. 4GB
      --tolerance <TOLERANCE>  [default: 0.000000001]
  -q, --quiet                  Suppress notes and warnings
  -h, --help                   Print help
```

## `kalq analyze forecast`

```text
AutoETS or MSTL + AutoETS forecast with 80% and 95% prediction intervals

Usage: kalq analyze forecast [OPTIONS] --table <TABLE> --date <DATE> --value <VALUE> --horizon <HORIZON>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --date <DATE>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --value <VALUE>        
      --horizon <HORIZON>    
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --group <GROUP>        
  -q, --quiet                Suppress notes and warnings
      --season <SEASON>      
  -h, --help                 Print help
```

## `kalq analyze trend`

```text
Fitted trend curve (linear, log, exp, poly2, power) with R² and p-values

Usage: kalq analyze trend [OPTIONS] --table <TABLE> --x <X> --y <Y>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --x <X>                
      --threads <THREADS>    Engine threads
      --y <Y>                
      --kind <KIND>          [default: linear]
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --group <GROUP>        
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze column-profile-deep`

```text
Deep numeric column profile (histogram, normality, outliers, AIC distribution fits)

Usage: kalq analyze column-profile-deep [OPTIONS] --table <TABLE> --column <COLUMN>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --column <COLUMN>      
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze decompose`

```text
SQL decomposition tree ranking dimension splits by variance explained

Usage: kalq analyze decompose [OPTIONS] --table <TABLE> --measure <MEASURE> --dims <DIMS>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --measure <MEASURE>    
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --agg <AGG>            [default: sum]
      --threads <THREADS>    Engine threads
      --dims <DIMS>          
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --filters <FILTERS>    Optional JSON object of dimension filters, e.g. '{"region":"EU"}'
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze anomalies`

```text
Time-series anomaly detection (robust_z, iqr, stl_resid)

Usage: kalq analyze anomalies [OPTIONS] --table <TABLE> --date <DATE> --value <VALUE>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --date <DATE>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --value <VALUE>        
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --method <METHOD>      [default: robust_z]
      --group <GROUP>        
  -q, --quiet                Suppress notes and warnings
      --season <SEASON>      
  -h, --help                 Print help
```

## `kalq analyze goal-seek`

```text
Solve a formula for a target output using Brent's root finder

Usage: kalq analyze goal-seek [OPTIONS] --formula <FORMULA> --variable <VARIABLE> --target <TARGET> --lower <LOWER> --upper <UPPER>

Options:
      --formula <FORMULA>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --variable <VARIABLE>  
      --target <TARGET>      
      --threads <THREADS>    Engine threads
      --lower <LOWER>        
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
      --upper <UPPER>        
  -h, --help                 Print help
```

## `kalq analyze data-table-1d`

```text
1-D what-if sensitivity table over a formula

Usage: kalq analyze data-table-1d [OPTIONS] --formula <FORMULA> --inputs <INPUTS>

Options:
      --formula <FORMULA>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --inputs <INPUTS>      JSON array of one GridInput: [{"name":"x","start":1,"end":10,"steps":10}]
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze data-table-2d`

```text
2-D what-if sensitivity grid over a formula

Usage: kalq analyze data-table-2d [OPTIONS] --formula <FORMULA> --inputs <INPUTS>

Options:
      --formula <FORMULA>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --inputs <INPUTS>      JSON array of two GridInputs
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze tornado`

```text
Tornado sensitivity chart (±% around a JSON baseline object)

Usage: kalq analyze tornado [OPTIONS] --formula <FORMULA> --baseline <BASELINE>

Options:
      --formula <FORMULA>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --baseline <BASELINE>  JSON object of baseline inputs, e.g. '{"x":10,"y":20}'
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --percent <PERCENT>    [default: 10]
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze key-drivers`

```text
Rank numeric and categorical drivers of a target column

Usage: kalq analyze key-drivers [OPTIONS] --table <TABLE> --target <TARGET> --candidates <CANDIDATES>

Options:
      --json                     Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>            
      --project <DIR>            Project directory (default: current directory, walking up to find project.yaml)
      --target <TARGET>          
      --candidates <CANDIDATES>  
      --threads <THREADS>        Engine threads
      --memory-limit <SIZE>      Engine memory limit, e.g. 4GB
  -q, --quiet                    Suppress notes and warnings
  -h, --help                     Print help
```

## `kalq analyze stats`

```text
describe | corr | regress | ttest | anova

Usage: kalq analyze stats [OPTIONS] <COMMAND>

Commands:
  describe  
  corr      
  regress   
  ttest     
  anova     
  help      Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze stats describe`

```text
Usage: kalq analyze stats describe [OPTIONS] <TABLE> <COLUMN>

Arguments:
  <TABLE>   
  <COLUMN>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze stats corr`

```text
Usage: kalq analyze stats corr [OPTIONS] <TABLE> <X> <Y>

Arguments:
  <TABLE>  
  <X>      
  <Y>      

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --method <METHOD>      [default: pearson]
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze stats regress`

```text
Usage: kalq analyze stats regress [OPTIONS] --y <Y> <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --y <Y>                
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --x <X>                Predictor columns (repeatable or comma-separated)
      --no-intercept         
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --se <SE>              [default: ordinary]
      --huber                
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze stats ttest`

```text
Usage: kalq analyze stats ttest [OPTIONS] <TABLE> <COLUMN>

Arguments:
  <TABLE>   
  <COLUMN>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --mu <MU>              [default: 0]
      --column2 <COLUMN2>    Second sample (Welch) or paired column
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --paired               
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze stats anova`

```text
Usage: kalq analyze stats anova [OPTIONS] --value <VALUE> --group <GROUP> <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --value <VALUE>        
      --group <GROUP>        
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze montecarlo`

```text
Monte Carlo simulation

Usage: kalq analyze montecarlo [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --spec <SPEC>          YAML spec: distributions, model, n, seed, levels
      --dist <DIST>          Repeatable: name=normal(100,15)
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --model <MODEL>        Arithmetic over distribution names, e.g. "sales - cost" (default: sum)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --n <N>                
  -q, --quiet                Suppress notes and warnings
      --seed <SEED>          
      --level <LEVEL>        VaR/TVaR levels (repeatable)
  -h, --help                 Print help
```

## `kalq analyze actuarial`

```text
lifetable | chainladder | mack | bf | capecod

Usage: kalq analyze actuarial [OPTIONS] <COMMAND>

Commands:
  leecarter    Lee–Carter mortality SVD, optional deaths matching, and drift forecasts
  lifetable    
  chainladder  
  mack         
  bf           
  capecod      
  help         Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze actuarial leecarter`

```text
Lee–Carter mortality SVD, optional deaths matching, and drift forecasts

Usage: kalq analyze actuarial leecarter [OPTIONS] --table <TABLE> --age <AGE> --year <YEAR> --deaths <DEATHS> --exposure <EXPOSURE>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --age <AGE>            
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --year <YEAR>          
      --deaths <DEATHS>      
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --exposure <EXPOSURE>  
  -q, --quiet                Suppress notes and warnings
      --horizon <HORIZON>    [default: 5]
      --refit                
  -h, --help                 Print help
```

## `kalq analyze actuarial lifetable`

```text
Usage: kalq analyze actuarial lifetable [OPTIONS] --age <AGE> <TABLE>

Arguments:
  <TABLE>  

Options:
      --age <AGE>            
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --qx <QX>              
      --deaths <DEATHS>      
      --threads <THREADS>    Engine threads
      --exposure <EXPOSURE>  
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
      --radix <RADIX>        [default: 100000]
  -h, --help                 Print help
```

## `kalq analyze actuarial chainladder`

```text
Usage: kalq analyze actuarial chainladder [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --columns <COLUMNS>    Development columns in order (one row per origin, oldest first)
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze actuarial mack`

```text
Usage: kalq analyze actuarial mack [OPTIONS] <TABLE>

Arguments:
  <TABLE>  

Options:
      --columns <COLUMNS>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze actuarial bf`

```text
Usage: kalq analyze actuarial bf [OPTIONS] --prior <PRIOR> <TABLE>

Arguments:
  <TABLE>  

Options:
      --columns <COLUMNS>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --prior <PRIOR>        Column of a-priori ultimate losses
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze actuarial capecod`

```text
Usage: kalq analyze actuarial capecod [OPTIONS] --premium <PREMIUM> <TABLE>

Arguments:
  <TABLE>  

Options:
      --columns <COLUMNS>    
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --premium <PREMIUM>    Column of earned premiums
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq analyze fit`

```text
Curve fit y ~ f(x)

Usage: kalq analyze fit [OPTIONS] --x <X> --y <Y> <TABLE>

Arguments:
  <TABLE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --x <X>                
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --y <Y>                
      --model <MODEL>        linear | poly | exp | power | logistic [default: linear]
      --threads <THREADS>    Engine threads
      --degree <DEGREE>      
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq chart`

```text
Build a chart (standalone HTML)

Usage: kalq chart [OPTIONS] [TABLE]

Arguments:
  [TABLE]  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --sql <SQL>            
      --mark <MARK>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --x <X>                
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --y <Y>                
      --agg <AGG>            
  -q, --quiet                Suppress notes and warnings
      --color <COLOR>        
      --size <SIZE>          
      --time <TIME>          
      --title <TITLE>        
      --out <OUT>            
      --spec <SPEC>          Chart spec YAML/JSON (flags override it)
      --save <NAME>          Store the spec under charts/ in the project
  -h, --help                 Print help
```

## `kalq dashboard`

```text
Render saved charts into one dashboard page

Usage: kalq dashboard [OPTIONS] [COMMAND]

Commands:
  list    
  show    
  render  
  export  
  help    Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --charts <CHARTS>      Comma-separated saved chart names (default: all)
  -q, --quiet                Suppress notes and warnings
      --out <OUT>            
      --title <TITLE>        
  -h, --help                 Print help
```

## `kalq dashboard list`

```text
Usage: kalq dashboard list [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq dashboard show`

```text
Usage: kalq dashboard show [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq dashboard render`

```text
Usage: kalq dashboard render [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --page <PAGE>          
      --filters <FILTERS>    
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --cross <CROSS>        
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --theme <THEME>        
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq dashboard export`

```text
Usage: kalq dashboard export [OPTIONS] --out <OUT> <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --out <OUT>            
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq export`

```text
Export a table or query result

Usage: kalq export [OPTIONS] --out <OUT> [TABLE]

Arguments:
  [TABLE]  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --sql <SQL>            
      --out <OUT>            
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq bundle`

```text
Write a checksummed project bundle (zip)

Usage: kalq bundle [OPTIONS] --out <OUT>

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --copy-outside         Copy external table files into data/ and update the project
      --out <OUT>
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq verify-bundle`

```text
Verify a bundle's checksums

Usage: kalq verify-bundle [OPTIONS] <FILE>

Arguments:
  <FILE>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq run`

```text
Run code in a new interpreter (python, js, r, julia) with project tables as inputs

Usage: kalq run [OPTIONS] --lang <LANG> [CODE]

Arguments:
  [CODE]  Code to run (or use --file)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --lang <LANG>          
      --file <FILE>          
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --input <INPUT>        Input table (repeatable): `Sales` or `file.parquet!Orders`; available as kalq.tables["Sales"]
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
      --save-output <NAME>   Save output tables (kalq.output(...)) as Parquet under data/ and register them
  -q, --quiet                Suppress notes and warnings
      --timeout <TIMEOUT>    Kill the kernel run after this many seconds
  -h, --help                 Print help
```

## `kalq kernels`

```text
List the available kernel languages and versions

Usage: kalq kernels [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq plugin`

```text
Sandboxed WASM plugins

Usage: kalq plugin [OPTIONS] <COMMAND>

Commands:
  new      Create a vectorised WASM plugin template
  list     List installed plugins and their functions
  install  Validate a plugin directory (plugin.toml + plugin.wasm) and copy it into plugins/
  call     Call a plugin function over table columns
  help     Print this message or the help of the given subcommand(s)

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq plugin new`

```text
Create a vectorised WASM plugin template

Usage: kalq plugin new [OPTIONS] <NAME>

Arguments:
  <NAME>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq plugin list`

```text
List installed plugins and their functions

Usage: kalq plugin list [OPTIONS]

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq plugin install`

```text
Validate a plugin directory (plugin.toml + plugin.wasm) and copy it into plugins/

Usage: kalq plugin install [OPTIONS] <DIR>

Arguments:
  <DIR>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq plugin call`

```text
Call a plugin function over table columns

Usage: kalq plugin call [OPTIONS] --table <TABLE> --args <ARGS> <PLUGIN> <FUNCTION>

Arguments:
  <PLUGIN>    
  <FUNCTION>  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --table <TABLE>        
      --args <ARGS>          Argument columns in the function's argument order
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --out <OUT>            Output column name (default: the function name)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -n, --limit <LIMIT>        [default: 20]
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq mcp`

```text
Run the MCP stdio server (execs kalq-mcp)

Usage: kalq mcp [OPTIONS] [ARGS]...

Arguments:
  [ARGS]...  

Options:
      --json                 Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
      --project <DIR>        Project directory (default: current directory, walking up to find project.yaml)
      --threads <THREADS>    Engine threads
      --memory-limit <SIZE>  Engine memory limit, e.g. 4GB
  -q, --quiet                Suppress notes and warnings
  -h, --help                 Print help
```

## `kalq-mcp`

```text
usage: kalq-mcp [--project DIR] [--read-only] [--threads N] [--memory-limit SIZE]
       (project defaults to $KALQ_PROJECT, then the current directory)
```

## `kalq-studio`

```text
Local GUI server for Kalq Studio

Usage: kalq-studio [OPTIONS]

Options:
      --project <PROJECT>  Project directory (defaults to current directory; searches parents for project.yaml) [default: .]
      --port <PORT>        Port to bind on 127.0.0.1 (0 picks an available ephemeral port) [default: 0]
      --no-open            Do not automatically open the browser
      --read-only          Open project in read-only mode
  -h, --help               Print help
```

## Formula discovery and authoring

```sh
kalq formula list [--category 'Statistical (conditional)'] [--json] [--markdown]
kalq formula describe MEDIANIFS
kalq formula validate '=MEDIANIFS(Sales[Amount],Sales[Region],"North")' --table Sales
kalq formula suggest 'median amount where region is north' --table Sales
kalq formula saved
kalq formula remove NAME
```

`list` and `describe` work without a project. The catalog is generated from the formula
registry; `--markdown` emits the complete reference. `validate` compiles without scanning
data. Suggestions use deterministic phrase matching and real table columns.
`formula saved` lists saved expressions (the former `formula list` behavior).

## Derived tables and calculated columns

```sh
kalq table create NetSales --from Sales --calc 'Net=[@Amount]*0.9' --where '=[@Amount]>100'
kalq table create Summary --sql 'SELECT Region, sum(Amount) AS Revenue FROM Sales GROUP BY Region'
kalq table create Draft --empty 'a:int,b:text'
kalq table create Snapshot --from Sales --materialize
kalq table calc list NetSales
kalq table calc add NetSales Tax '=[@Net]*0.1'
kalq table calc rename NetSales Tax VAT
kalq table calc rm NetSales VAT
```

Choose exactly one source: `--from`, `--sql`, or `--empty`. Repeat `--calc` to add
columns in dependency order. The predicate runs after calculated columns.
Empty schemas accept `int`, `number`, `text`, `bool`, `date`, and `datetime`.
The default is a live DuckDB view. Definitions are saved in `derived-tables.json`
and rebuilt when the project opens; pasted CSV sources are saved under `data/`.
`--materialize` writes Parquet and registers it as a project table.
Rename/delete return a list of dependents and leave the column intact while dependents exist.
MCP exposes `kalq_formula_catalog`, `kalq_formula_validate`, `kalq_formula_complete`,
`kalq_formula_from_intent`, and `kalq_create_table`; creation is disabled in read-only sessions.

For imported tables, `table calc` exposes calculated columns through `<Table>__calc`.
Table browsing uses that view automatically; direct SQL can query the view explicitly.
Calculated columns can reference earlier calculated columns in the same table.
Definitions and original formulas live in `derived-tables.json`; edits to tables created
with `--materialize` rewrite their Parquet snapshot.
