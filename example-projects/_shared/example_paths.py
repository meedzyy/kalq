"""Where an example keeps its data (stdlib only).

Kalq project SQL may read only the project's own `data/` and `.cache/` folders, so every
example keeps its fetched or generated inputs inside its Kalq project, in
`<example>/kalq-project/data/raw/` (gitignored). Manifests name those files relative to the
project (`data/raw/<file>`), never with `../`.
"""

from __future__ import annotations

from pathlib import Path

PROJECT = "kalq-project"


def project_dir(example: Path) -> Path:
    """The example's Kalq project folder."""
    return Path(example) / PROJECT


def data_dir(example: Path) -> Path:
    """The Kalq project's data folder (readable by project SQL)."""
    return project_dir(example) / "data"


def raw_dir(example: Path) -> Path:
    """Fetched or generated inputs: `<example>/kalq-project/data/raw/` (gitignored)."""
    return data_dir(example) / "raw"


def manifest_path(name: str) -> str:
    """A raw input file as a table source path in project.yaml (relative to the project)."""
    return f"data/raw/{name}"


def example_path(name: str) -> str:
    """A raw input file relative to the example folder (as replay.yaml lists imports)."""
    return f"{PROJECT}/data/raw/{name}"


def import_linked(runner, path: Path, name: str) -> None:
    """`kalq import --link` a raw file, then make its manifest path project-relative at once.

    kalq stores the linked file's absolute path; it is rewritten to `data/raw/<file>` before
    the next kalq call, so a failure midway never leaves an absolute path in project.yaml.
    """
    path = Path(path)
    runner.call(["import", path, "--name", name, "--link"], label="import:" + name)
    manifest = Path(runner.project) / "project.yaml"
    text = manifest.read_text()
    for absolute in {str(path.resolve()), str(path)}:
        text = text.replace(absolute, manifest_path(path.name))
    manifest.write_text(text)
