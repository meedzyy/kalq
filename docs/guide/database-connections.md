# Database connections in Kalq 0.1

Database connections are not available in Kalq 0.1; they arrive in a later version.

This applies to SQLite files, DuckDB database files, Postgres and MySQL connections, including saved project sources and database discovery. CSV, TSV, Parquet, JSON, and Excel file sources remain available. HTTP can require the httpfs extension.

The `db-connect` Cargo feature is for development and compatibility testing of the deferred feature. It is off by default. Release builds must omit it.

Automatic imports treat `.db`, `.sqlite`, `.sqlite3` and `.duckdb` names as database requests before checking the file. For CSV content with one of these suffixes, use `kalq import file.db --format csv`. Library callers can use `import_file_with_format` to declare the format explicitly.
