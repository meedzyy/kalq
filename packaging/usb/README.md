# Prepare a USB copy

If you received a USB copy, open **START-HERE.html** in Kalq-USB. The steps below are for the person making the copy.

Use Bash and Python 3.11+ on a Mac or Linux. Start from a **clean checkout of
the matching release tag**. The offline guides, examples, LICENSE and NOTICE come
from this checkout. Review it for extra local files and check the example sources
before distributing. Within docs and example-projects the script skips hidden
files, Python caches and anything named raw, cache, out or site. Other extra files
can be copied. Before you share a finished kit, check it, programs included, for
private paths and personal details. The script never fetches data.

Download the archives for the computers you want to cover, from a single release,
into `downloads/`. Each archive adds its own program folder. ARM Linux uses `Linux/arm64`. For a Mac whose chip
you don't know, take both Mac archives. The Windows archive is new in this release and nobody has tried it yet.
Include the release's `SHA256SUMS` in the same folder. By default, assembly stops if it is
missing or a selected archive has a missing or incorrect checksum.

The x86_64 Linux folder also carries the SQLite scanner and its licence under
`Linux/duckdb-extensions/`. Keep that directory beside the programs. Assembly
checks the scanner against the matching tag's extension manifest and the licence
against the tag's copy. It stops if either file is missing or differs, even with
`--allow-unverified`. This version doesn't use the scanner: it can't import SQLite files on any
computer.

```sh
packaging/usb/make-usb.sh --from downloads --out prepared
```

If you deliberately want to assemble a local copy without a checksum file,
add `--allow-unverified` to the command. The script warns that archive integrity
is unverified. If `SHA256SUMS` is present, all checks still apply.

The assembler leaves an existing **prepared/Kalq-USB** alone. Copy the whole
folder to the drive. Choose a new location if a copy is already there. Open **START-HERE.html**. The recipient needs a browser and a
writable copy on their computer. The Mac launcher opens Studio on the six-row
Sales project; Linux users start it from a terminal. Ten research examples include offline results. The other five are
**bring your own data**. See the [example index](../../example-projects/INDEX.md)
for download instructions and provider credits.

The remaining steps are for developers in the source checkout.

Run `python3 -m unittest discover -s packaging/usb -p test_usb.py` to check
archive assembly and checksums offline with synthetic release files.

For a local smoke test on x86_64 Linux, first build the three debug binaries.
With the matching gzip file available locally, use these commands to stage
the pinned scanner and licence in `target/debug` and run the smoke test offline.

```sh
python3 scripts/fetch-sqlite-extension.py --target x86_64-unknown-linux-gnu \
  --stage target/debug --local-gz /path/to/sqlite_scanner.duckdb_extension.gz
python3 packaging/usb/test_usb.py target/debug
```

The smoke test includes a synthetic Windows layout alongside the four others. Native Windows
and macOS launcher checks still require those systems. The Windows launcher here (Start Kalq Studio.bat)
has not been run; a workflow for the separate Windows kit (`.github/workflows/windows.yml`) is written but we have not seen it pass yet.
